//! Pick the snippet from the space left below the specimen. Every language
//! uses the same band, keeping the heading and samples steady during rotation.
use super::*;
use crate::g2::doc_preview::code::shape::{self, Elide};
use gpui::{canvas, point, Bounds, ContentMask, Point};

#[path = "editor.rs"]
mod editor;

pub(super) struct Placed {
    lines: Vec<Option<Bounds<Pixels>>>,
    pub(super) facts: Point<Pixels>,
    pub(super) code: Option<Bounds<Pixels>>,
    pub(super) variant: usize,
    numbers: Vec<GlyphRun>,
    titles: Vec<GlyphRun>,
    title_height: Pixels,
}

#[derive(Clone, Copy)]
struct Frame {
    width: f32,
    height: f32,
    scale: f32,
    ratio: f32,
    column: bool,
    terminal: Option<(f32, f32)>,
}

impl Frame {
    fn inset(self) -> f32 {
        let pad = if self.column { 12. } else { font::SIDE as f32 };
        (pad * self.ratio).round().min((self.width * 0.1).floor())
    }

    fn room(self) -> f32 {
        (self.width - 2. * self.inset()).max(0.)
    }

    fn snap(self, value: f32) -> Pixels {
        px((value * self.scale).round() / self.scale)
    }

    fn place(
        self,
        sizes: impl ExactSizeIterator<Item = (u32, u32)>,
        facts: (f32, f32),
        examples: bool,
    ) -> Placed {
        let rich = sizes.len() == font::SPECIMEN_LINES;
        let room = self.room();
        let centered = |width| self.snap((self.width - width) * 0.5);
        let left = |width| {
            if rich {
                centered(width)
            } else {
                px(self.inset())
            }
        };
        let group = if self.column {
            14.
        } else {
            font::SPACING as f32
        } * self.ratio;
        let within = (3. * self.ratio).round();
        let row = self.terminal.map_or_else(
            || (if self.column { 19. } else { 26. }) * self.ratio,
            |(_, cell)| cell,
        );
        let min_row = if self.terminal.is_some() {
            row
        } else {
            row * 0.82
        };
        let padding = editor::padding(self.ratio);
        let margin = if self.column {
            12.
        } else {
            font::MIN_TOP as f32
        } * self.ratio;
        let available = (self.height - 2. * margin.min(self.height * 0.08) - facts.1).max(0.);
        let code = rich && examples && room >= 100. * self.ratio && available >= 48. * self.ratio;
        let mut lines = Vec::with_capacity(sizes.len());
        let mut largest_sentence = 0.;
        for (i, (w, h)) in sizes.enumerate() {
            if i == 4 {
                largest_sentence = w as f32 / self.scale;
            }
            let factor = (room / (w as f32 / self.scale)).min(1.);
            // In a narrow card omit a repeated size before making all three sentences tiny.
            let repeated = rich && !self.column && (4..6).contains(&i);
            if repeated && factor < 0.72 {
                lines.push(None);
                continue;
            }
            let w = w as f32 * factor / self.scale;
            let h = h as f32 * factor / self.scale;
            let gap = match i {
                2 | 3 if rich => within,
                5 | 6 if rich && self.column => within,
                5 | 6 if rich => within * 2.,
                _ => group,
            };
            lines.push(Some((w, h, gap)));
        }
        let total = |lines: &[Option<(f32, f32, f32)>]| {
            lines
                .iter()
                .flatten()
                .map(|(_, h, gap)| h + gap)
                .sum::<f32>()
        };
        // Choose before omitting any samples: a shorter pane must never gain
        // extra code lines just because the pangram no longer fits.
        let title = editor::title_height(self.ratio);
        let spare = available - total(&lines) - group - 2. * padding - title;
        let variant = if code && room >= 165. * self.ratio {
            font::CODE_ROWS
                .iter()
                .rposition(|&n| spare >= n as f32 * min_row)
                .unwrap_or(0)
        } else {
            0
        };
        let code_height = (font::CODE_ROWS[variant] as f32 * row).min(spare.max(min_row));
        let editor_height = title + code_height + 2. * padding;
        let reserved = if code { editor_height + group } else { 0. };
        // Keep the headline and caption even when the pane is only a few lines tall.
        // A compact sentence is a single group: never display a fragment of it.
        let order: &[&[usize]] = if !rich {
            &[&[2], &[1]]
        } else if self.column {
            &[&[4, 5, 6], &[1, 2], &[3]]
        } else {
            &[&[6], &[5], &[1, 2], &[4], &[3]]
        };
        for indices in order {
            if total(&lines) + reserved <= available {
                break;
            }
            for &i in *indices {
                if let Some(line) = lines.get_mut(i) {
                    *line = None;
                }
            }
        }
        let natural = total(&lines) + reserved;
        let shrink = (available / natural.max(1.)).min(1.);
        let mut y = ((self.height - facts.1 - natural * shrink) * 0.5).max(0.);
        let heading = point(left(facts.0), self.snap(y));
        y += facts.1;
        let lines = lines
            .into_iter()
            .map(|line| {
                let (w, h, gap) = line?;
                y += gap * shrink;
                let at = point(left(w * shrink), self.snap(y));
                y += h * shrink;
                Some(Bounds::new(at, size(px(w * shrink), px(h * shrink))))
            })
            .collect::<Vec<_>>();
        let code = code.then(|| {
            let em = self.terminal.map_or_else(
                || font::SAMPLE_SIZES[usize::from(self.column)] as f32 * self.ratio,
                |(em, _)| em,
            );
            let minimum = editor::min_width(self.column, variant, em, self.ratio).min(room);
            // Cap Quick Look halfway to the full sentence, before fitting the pane.
            let maximum = if self.column {
                room
            } else {
                minimum + (largest_sentence - minimum).max(0.) * 0.5
            };
            let inset = lines[4..]
                .iter()
                .flatten()
                .fold(centered(minimum), |x, line| x.min(line.left()))
                .max(centered(maximum));
            let at = point(inset, self.snap(y + group * shrink));
            // Mirror the snapped inset so both edges land on the same pixel grid.
            Bounds::new(
                at,
                size(
                    px(self.width) - at.x * 2.,
                    self.snap(editor_height * shrink),
                ),
            )
        });
        Placed {
            lines,
            facts: heading,
            code,
            variant,
            numbers: Vec::new(),
            titles: Vec::new(),
            title_height: self.snap(title * shrink),
        }
    }
}

impl FontView {
    fn layout(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        if self.visible && window.is_visible() {
            self.refresh(scale);
        }
        let frame = Frame {
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            scale,
            ratio: self.theme.size_ratio as f32,
            column: self.page.column,
            terminal: self.theme.terminal_px.and_then(|_| {
                let em = self.page.code_size? as f32 / scale;
                let cell = self.examples.images.first()?.0.size(0).height.0 as f32 / scale;
                // Allow other languages a little more ascent/descent than Markdown
                // without reflowing the whole preview on each rotation.
                Some((em, cell.max((em * 1.35).ceil())))
            }),
        };
        let room = frame.room();
        if room != self.facts_room {
            self.facts_room = room;
            self.facts = None;
        }
        if self.facts.is_none()
            && self.drawn()
            && let Some(catalog) = &self.catalog
        {
            let text = self.page.facts_line(catalog);
            let (_, run, _) = shape::elided(
                window,
                &text,
                &self.metrics.font,
                self.metrics.caption,
                px(room),
                Elide::End,
            );
            // Layout the shortened run, but copy the full name and style, including an elided tail.
            self.facts = Some((text, Rc::new(run)));
            self.placed = None;
        }
        let key = (
            frame.width.to_bits(),
            frame.height.to_bits(),
            scale.to_bits(),
        );
        if self.placed.as_ref().is_none_or(|(at, _)| *at != key) {
            let facts = self.facts.as_ref().map_or((0., 0.), |(_, run)| {
                let line = run.line();
                (line.width.into(), (line.ascent + line.descent).into())
            });
            self.placed = self.shown.as_ref().filter(|_| self.drawn()).map(|shown| {
                let sizes = shown.images.iter().map(|(_, size)| *size);
                let examples = self.examples.available();
                let mut placed = frame.place(sizes, facts, examples);
                placed.prepare_editor(&self.metrics, window);
                (key, placed)
            });
        }
        if let (Some((_, placed)), Some((text, run))) = (&self.placed, &self.facts) {
            let line = run.line();
            let band = Bounds::new(
                bounds.origin + placed.facts,
                size(line.width, line.ascent + line.descent),
            );
            self.selection.layout(text, run, band, bounds);
        }
        self.prepare_examples(window, cx);
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &gpui::App) {
        self.painted.set(self.painted.get() + 1);
        let (Some(shown), Some((_, placed))) =
            (self.shown.as_ref().filter(|_| self.drawn()), &self.placed)
        else {
            return;
        };
        for (rect, (image, _)) in placed.lines.iter().zip(&shown.images) {
            if let Some(rect) = rect.filter(|rect| !rect.is_empty()) {
                let rect = Bounds::new(bounds.origin + rect.origin, rect.size);
                let _ =
                    window.paint_image(rect, rect, Default::default(), Arc::clone(image), 0, false);
            }
        }
        if let Some((_, run)) = &self.facts {
            let at = bounds.origin + placed.facts + point(px(0.), run.line().ascent);
            self.selection.draw(run, at, self.theme.muted, window, cx);
        }
        self.paint_editor(bounds.origin, window);
    }
}

impl Render for FontView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (laid, painted) = (cx.entity(), cx.entity());
        let root = if self.visible && self.page.active {
            SelectableText::gestures(cx, |view| &mut view.selection, Self::select_all_text)
        } else {
            gpui::div()
        };
        root.relative()
            .size_full()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        laid.update(cx, |view, cx| {
                            view.layout(bounds, window, cx);
                            std::mem::take(&mut view.released)
                        })
                    },
                    move |bounds, released, window, cx| {
                        for image in released {
                            let _ = window.drop_image(image);
                        }
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            painted.read(cx).paint(bounds, window, cx)
                        });
                    },
                )
                .size_full(),
            )
            .children(self.example_layers(window, cx))
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
