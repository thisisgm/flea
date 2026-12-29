//! Place the metadata and static specimen on one leading edge in either surface.
use super::*;
use crate::g2::doc_preview::code::shape::{self, Elide};
use gpui::{canvas, point, px, Bounds, ContentMask, Point};

pub(super) struct Placed {
    lines: Vec<Option<Bounds<Pixels>>>,
    pub(super) facts: Point<Pixels>,
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Display,
    Charset,
    Sentences,
    Code,
}

impl Group {
    fn of(index: usize) -> Self {
        match index {
            0 => Self::Display,
            1..=3 => Self::Charset,
            4..=6 => Self::Sentences,
            _ => Self::Code,
        }
    }
}

#[derive(Clone, Copy)]
struct Row {
    height: f32,
    raster: (f32, f32),
    pad: (f32, f32),
}

#[derive(Clone, Copy)]
struct Frame {
    width: f32,
    height: f32,
    window_scale: f32,
    ratio: f32,
    column: bool,
}

impl Frame {
    fn inset(self) -> f32 {
        let pad = if self.column { 23. } else { font::SIDE as f32 };
        (pad * self.ratio).round().min((self.width * 0.1).floor())
    }

    fn room(self) -> f32 {
        (self.width - 2. * self.inset()).max(0.)
    }

    fn snap(self, value: f32) -> Pixels {
        px((value * self.window_scale).round() / self.window_scale)
    }

    fn spaced(
        self,
        rows: impl Iterator<Item = Option<Row>>,
        rich: bool,
    ) -> impl Iterator<Item = Option<(Row, f32)>> {
        let group = if self.column {
            14.
        } else {
            font::SPACING as f32
        } * self.ratio;
        let within = (3. * self.ratio).round();
        let mut previous = None;
        rows.enumerate().map(move |(i, row)| {
            let row = row?;
            let current = Group::of(i);
            let gap = if rich && previous == Some(current) {
                if current == Group::Sentences && !self.column {
                    within * 2.
                } else {
                    within
                }
            } else {
                group
            };
            previous = Some(current);
            Some((row, gap))
        })
    }

    fn place(
        self,
        sizes: impl ExactSizeIterator<Item = (u32, u32)> + Clone,
        facts_height: f32,
        raster_scale: f32,
        padded: bool,
    ) -> Placed {
        let rich = sizes.len() >= font::SPECIMEN_LINES;
        let room = self.room();
        let border = if padded { 2 } else { 0 };
        let logical = |extent: u32, border| {
            let extent = extent.saturating_sub(border) as f32 / raster_scale;
            // Native sheets round the logical box to device pixels before adding the border.
            if rich {
                extent.round()
            } else {
                extent
            }
        };
        let fit = |width| {
            let width = logical(width, border).max(1.);
            // Allow one logical pixel of slack to keep near-fits at native raster size.
            if room > 0. && width <= room + 1. {
                1.
            } else {
                (room / width).min(1.)
            }
        };
        let group_fit = |start| {
            sizes
                .clone()
                .skip(start)
                .take(3)
                .filter(|&size| size != (1, 1))
                .map(|(width, _)| width)
                .max()
                .map_or(1., fit)
        };
        let charset_fit = group_fit(1);
        let sentence_fit = if rich && self.column {
            group_fit(4)
        } else {
            1.
        };
        let top_pad = if self.column {
            (20. * self.ratio).round().min((self.height * 0.08).floor())
        } else {
            (font::MIN_TOP as f32 * self.ratio).min(self.height * 0.08)
        };
        let available = (self.height - 2. * top_pad - facts_height).max(0.);
        let mut lines: Vec<_> = sizes
            .enumerate()
            .map(|(i, (w, h))| {
                // The rasterizer emits a single transparent pixel for a skipped row.
                if (w, h) == (1, 1) {
                    return None;
                }
                let factor = match Group::of(i) {
                    Group::Charset if rich => charset_fit,
                    Group::Sentences if rich && self.column => sentence_fit,
                    _ => fit(w),
                };
                let repeated = rich && !self.column && (4..6).contains(&i);
                if repeated && factor < 0.72 {
                    return None;
                }
                let y_border = if rich && Group::of(i) == Group::Code {
                    0
                } else {
                    border
                };
                let device_pixel = factor / raster_scale;
                Some(Row {
                    height: logical(h, y_border) * factor,
                    raster: (w as f32 * device_pixel, h as f32 * device_pixel),
                    pad: (
                        border as f32 * device_pixel / 2.,
                        y_border as f32 * device_pixel / 2.,
                    ),
                })
            })
            .collect();
        let total = |lines: &[Option<Row>]| {
            self.spaced(lines.iter().copied(), rich)
                .flatten()
                .map(|(row, gap)| row.height + gap)
                .sum::<f32>()
        };
        // In a shallow pane the specimen takes priority over its code sample.
        // The compact sentence is one group, so it never ends mid-sentence.
        let order: &[&[usize]] = if !rich {
            &[&[2], &[1]]
        } else if self.column {
            &[&[font::SPECIMEN_LINES], &[4, 5, 6], &[1, 2], &[3]]
        } else {
            &[&[font::SPECIMEN_LINES], &[6], &[5], &[1, 2], &[4], &[3]]
        };
        for indices in order {
            if total(&lines) <= available {
                break;
            }
            for &i in *indices {
                if let Some(line) = lines.get_mut(i) {
                    *line = None;
                }
            }
        }
        let natural = total(&lines);
        let shrink = (available / natural.max(1.)).min(1.);
        let mut y = if self.column {
            top_pad
        } else {
            ((self.height - facts_height - natural * shrink) * 0.5).max(0.)
        };
        let left = self.snap(self.inset());
        let facts = point(left, self.snap(y));
        y += facts_height;
        let lines = self
            .spaced(lines.into_iter(), rich)
            .map(|line| {
                let (row, gap) = line?;
                y += gap * shrink;
                // Snap the logical box and then offset only the image for its raster border.
                let at = point(
                    (left - px(row.pad.0 * shrink)).max(px(0.)),
                    self.snap(y) - px(row.pad.1 * shrink),
                );
                y += row.height * shrink;
                Some(Bounds::new(
                    at,
                    size(px(row.raster.0 * shrink), px(row.raster.1 * shrink)),
                ))
            })
            .collect();
        Placed { lines, facts }
    }
}

impl FontView {
    #[cfg(test)]
    pub(crate) fn sample_bounds(&self) -> (&[Option<Bounds<Pixels>>], Point<Pixels>) {
        let (_, placed) = self.placed.as_ref().expect("the font sheet was laid out");
        (&placed.lines, placed.facts)
    }

    fn layout(&mut self, bounds: Bounds<Pixels>, window: &Window) {
        let scale = window.scale_factor();
        if self.visible && window.is_visible() {
            self.refresh(scale);
        }
        let frame = Frame {
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            window_scale: scale,
            ratio: self.theme.size_ratio as f32,
            column: self.page.column,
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
            let facts_height = self.facts.as_ref().map_or(0., |(_, run)| {
                let line = run.line();
                (line.ascent + line.descent).into()
            });
            self.placed = self.shown.as_ref().filter(|_| self.drawn()).map(|shown| {
                let sizes = shown.images.iter().map(|(_, size)| *size);
                (
                    key,
                    frame.place(sizes, facts_height, shown.raster_scale, shown.padded),
                )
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
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &gpui::App) {
        self.painted.set(self.painted.get() + 1);
        #[cfg(test)]
        self.painted_last.replace(None);
        let (Some(shown), Some((_, placed))) =
            (self.shown.as_ref().filter(|_| self.drawn()), &self.placed)
        else {
            return;
        };
        let images = shown.tinted.as_ref().unwrap_or(&shown.images);
        for (rect, (image, _)) in placed.lines.iter().zip(images) {
            if let Some(rect) = rect.filter(|rect| !rect.is_empty()) {
                let rect = Bounds::new(bounds.origin + rect.origin, rect.size);
                #[cfg(test)]
                if images
                    .last()
                    .is_some_and(|(last, _)| Arc::ptr_eq(last, image))
                {
                    self.painted_last.replace(Some(Arc::clone(image)));
                }
                let _ =
                    window.paint_image(rect, rect, Default::default(), Arc::clone(image), 0, false);
            }
        }
        if let Some((_, run)) = &self.facts {
            let at = bounds.origin + placed.facts + point(px(0.), run.line().ascent);
            self.selection.draw(run, at, self.theme.muted, window, cx);
        }
    }
}

impl Render for FontView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (laid, painted) = (cx.entity(), cx.entity());
        let root = if self.visible && self.page.active {
            SelectableText::gestures(cx, |view| &mut view.selection, Self::select_all_text)
        } else {
            gpui::div()
        };
        root.relative().size_full().child(
            canvas(
                move |bounds, window, cx| {
                    laid.update(cx, |view, _| {
                        view.layout(bounds, window);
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
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
