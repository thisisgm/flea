//! Track painting shares the row drop caption and keeps its name clear of that caption.
use super::*;
use crate::palette::Selection;
use crate::window::glass::producers;
use gpui::Hsla;

impl TrackElement {
    pub(super) fn paint_track(
        &mut self,
        bounds: Bounds<Pixels>,
        palette: Palette,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let marks = producers::row_marks(palette.background, palette.foreground, window, cx);
        let plane = producers::color(producers::Producer::Listing, palette.background, window, cx);
        let mut icons = crate::palette::RowIcons::new(plane, theme.surface);
        let paint = self.paint.borrow();
        paint.language_paint.borrow_mut().clear();
        let drawn = paint.drawn.as_ref().expect("prepainted track");
        let focus = &drawn.focus;
        let size_w = drawn.size_w;
        let view = &self.tracks[self.at];
        let held = self.held.as_deref();
        let active = view.slot == Slot::Active;
        let corner = crate::compositor::corner(cx);
        let width = f32::from(bounds.size.width);
        let metrics = &drawn.metrics;
        let left = bounds.origin.x;
        let grow = paint
            .drawn
            .as_ref()
            .map_or(Grow::default(), |drawn| drawn.grow);
        let top_of = |at: usize| {
            bounds.origin.y
                + px(grow.top(paint.first + at, self.row_height) - self.scroll_y.max(0.))
        };
        // The edited row's plate and edge take its band, so the refusal sits on the row's own ground.
        let row_box = |top: Pixels, w: f32, at: usize| {
            let height = grow.height(paint.first + at, self.row_height);
            Bounds::new(point(left, top), size(px(w), px(height)))
        };
        crate::window::glass::producers::paint(
            crate::window::glass::producers::Producer::Listing,
            bounds,
            palette.background,
            window,
            cx,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (at, (index, prepared, _)) in paint.visible.iter().enumerate() {
                if prepared.is_none() {
                    continue;
                }
                let top = top_of(at);
                let cursor = active && focus.cursor == Some(*index);
                let lifted = (!cursor && lifted_row(view, held, *index))
                    || focus.dropping(view.slot, *index);
                let selected = focus.marked(view.slot, *index);
                let jump = self.jump_matches.as_deref();
                if let Some(plate) = focus.plate_or_jump(&palette, view.slot, *index, lifted, jump)
                {
                    let ground = row_box(top, width, at);
                    if focus.dropping(view.slot, *index) {
                        let stroke = (row_box(top, EDGE, at), palette.accent_frame);
                        Selection::paint_row(plane, ground, plate, Some(stroke), window);
                    } else if focus.cursor_edge(view.slot, *index) {
                        crate::controls::paint_cursor(
                            ground,
                            plane,
                            plate,
                            palette.controls,
                            focus.strong(),
                            corner,
                            window,
                        );
                    } else {
                        crate::controls::paint_plate(ground, plate, corner, window);
                    }
                }
                if focus.menu_target == Some((view.slot, *index)) {
                    menu_target::paint(row_box(top, width, at), palette.accent_frame, window);
                }
                if let Some(prepared) = prepared {
                    let chevron = prepared.dir && (cursor || lifted);
                    for &(from, to) in prepared.washes(chevron, cursor) {
                        let line = prepared.name(chevron).line();
                        let x = left + px(cells_in(width, metrics, active, chevron, size_w).name_x);
                        let y = top + (px(self.band) - line.ascent - line.descent) / 2.;
                        window.paint_quad(fill(
                            Bounds::new(
                                point(x + from, y),
                                size(to - from, line.ascent + line.descent),
                            ),
                            if selected {
                                palette.selection.matched
                            } else {
                                palette
                                    .accent
                                    .opacity(crate::g2::file_search::run::RUN_WASH)
                            },
                        ));
                    }
                }
            }
            // One layer for every mark and glyph, so the scene orders the whole track once rather than once a line.
            let mut pictures_painted = 0;
            window.paint_layer(|window| {
                for (at, ((index, prepared, clip), picture)) in
                    paint.visible.iter().zip(&paint.pictures).enumerate()
                {
                    let Some(prepared) = prepared else { continue };
                    let top = top_of(at);
                    let caption = focus
                        .drop
                        .as_ref()
                        .filter(|(slot, row, _)| *slot == view.slot && *row == *index)
                        .and(paint.drop_line.as_ref())
                        .map(|line| &line.run);
                    let content = caption.map(|run| ContentMask {
                        bounds: Bounds::new(
                            point(left, top),
                            size(
                                (bounds.size.width
                                    - px(metrics.pad + metrics.gap)
                                    - run.line().width)
                                    .max(px(0.)),
                                px(self.row_height),
                            ),
                        ),
                    });
                    window.with_content_mask(
                        Some(content.unwrap_or(ContentMask { bounds })),
                        |window| {
                            let cursor = active && focus.cursor == Some(*index);
                            let lifted = (!cursor && lifted_row(view, held, *index))
                                || focus.dropping(view.slot, *index);
                            let chevron = prepared.dir && (cursor || lifted);
                            let lit = cursor || focus.dropping(view.slot, *index);
                            let mut inks = palette.row_ink(*clip, lit, lifted, view.dim);
                            if let Some(marks) = marks {
                                inks.chevron = if lit { marks.active } else { marks.muted_frame };
                                inks.mark = inks.chevron.opacity(inks.mark.a);
                                inks.clip = marks.muted_frame;
                            }
                            let selected = focus.marked(view.slot, *index);
                            let wash = focus.plate_or_jump(
                                &palette,
                                view.slot,
                                *index,
                                lifted,
                                self.jump_matches.as_deref(),
                            );
                            if selected {
                                inks.mark = palette.selection.file_icon(*clip == Clip::Cut);
                                inks.chevron = palette.selection.icon;
                                inks.clip = palette.selection.icon;
                            }
                            let geometry =
                                cells_in(width, metrics, drawn.shows_size, chevron, size_w);
                            let (mark_x, mark_y, mark) = mark_box(metrics, self.band);
                            let slot = Bounds::new(
                                point(left + px(mark_x), top + px(mark_y)),
                                size(px(mark), px(mark)),
                            );
                            let row_ground = wash.map_or(plane, |wash| plane.blend(wash));
                            let cut_ground = (*clip == Clip::Cut).then_some(row_ground);
                            let painted_plugin = paint
                                .plugin_icons
                                .get(at)
                                .and_then(|icon| icon.as_ref())
                                .is_some_and(|icon| {
                                    crate::g2::plugins::file_icons::paint_icon(
                                        icon, mark, slot, cut_ground, window, cx,
                                    )
                                });
                            // ColumnRow.qml: a thumbnail fills the whole mark slot, fitted whole, in place of the glyph.
                            let badge_slot = if painted_plugin {
                                slot
                            } else if let Some(picture) = picture {
                                let (slot_x, slot_y, side) = picture_box(metrics, self.band);
                                let pic_slot = Bounds::new(
                                    point(left + px(slot_x), top + px(slot_y)),
                                    size(px(side), px(side)),
                                );
                                paint_in_slot(picture, pic_slot, window);
                                pictures_painted += 1;
                                pic_slot
                            } else {
                                let (key, data) = prepared.mark.svg();
                                if !selected {
                                    inks.mark = icons.on(inks.mark, wash, None);
                                }
                                #[cfg(test)]
                                crate::bfx_cols_tests::record_mark(&key, slot);
                                if window
                                    .paint_svg(
                                        slot,
                                        key.clone(),
                                        Some(data),
                                        TransformationMatrix::unit(),
                                        inks.mark,
                                        cx,
                                    )
                                    .is_ok()
                                    && row_at(&view.rows, held, *index).is_some()
                                {
                                    paint.language_paint.borrow_mut().push(
                                        crate::row::language_capture::Painted {
                                            index: *index,
                                            key,
                                            data,
                                            ink: inks.mark,
                                            slot,
                                            label_x: f32::from(left) + geometry.name_x,
                                            cursor,
                                            hovered: self.focus.hover_lit(view.slot, *index),
                                            cut: *clip == Clip::Cut,
                                            opacity: inks.mark.a,
                                        },
                                    );
                                }
                                slot
                            };
                            if let Some(&pair) = paint.emblems.get(at) {
                                crate::row::emblems::paint(
                                    pair,
                                    badge_slot,
                                    row_ground,
                                    *clip == Clip::Cut,
                                    crate::row::emblems::Style::COMPACT,
                                    window,
                                    cx,
                                );
                            }
                            let name = prepared.name_for(chevron, cursor);
                            let name_x = left + px(geometry.name_x);
                            inks.name = if selected {
                                palette.selection.ink
                            } else if focus.strong() && focus.cursor_edge(view.slot, *index) {
                                let (bright, ordinary) =
                                    (palette.controls.bright, palette.foreground);
                                producers::cursor_name(bright, ordinary, window, cx)
                            } else {
                                let shade = prepared.hidden
                                    && !lit
                                    && !lifted
                                    && !focus.hover_lit(view.slot, *index);
                                name_ink(&palette, inks.name, shade, view.dim, window, cx)
                            };
                            #[cfg(test)]
                            name_ink_tests::record(*index, inks.name);
                            paint_line(name, name_x, top, self.band, inks.name, window);
                            let mut name_width = f32::from(name.line().width);
                            if let Some(location) = prepared.location.as_ref() {
                                let gap = GAP;
                                let bright = cursor
                                    || lifted
                                    || selected
                                    || self.focus.hover_lit(view.slot, *index);
                                paint_line(
                                    location,
                                    name_x + name.line().width + px(gap),
                                    top,
                                    self.band,
                                    if bright {
                                        inks.name
                                    } else {
                                        crate::window::glass::producers::text_ink(
                                            palette.metadata,
                                            window,
                                            cx,
                                        )
                                    },
                                    window,
                                );
                                name_width += gap + f32::from(location.line().width);
                            }
                            if let Some(Row::Listing(facts)) = row_at(&view.rows, held, *index) {
                                tags::paint(
                                    facts,
                                    point(left, top + px(self.band / 2.)),
                                    name_width,
                                    geometry,
                                    *clip,
                                    &theme,
                                    window,
                                );
                            }
                            if let (Some(size_run), Some(right)) =
                                (&prepared.size, geometry.size_right)
                            {
                                paint_line(
                                    size_run,
                                    left + px(right) - size_run.line().width,
                                    top,
                                    self.band,
                                    inks.name,
                                    window,
                                );
                            }
                            if let Some(x) = geometry.chevron_x {
                                let at = Bounds::new(
                                    point(left + px(x), top + px((self.band - CHEVRON) / 2.)),
                                    size(px(CHEVRON), px(CHEVRON)),
                                );
                                let chevron = if window.layout_mirrored() {
                                    CHEVRON_LEFT_SVG
                                } else {
                                    CHEVRON_SVG
                                };
                                if !selected {
                                    let active = marks.map_or(palette.foreground, |m| m.active);
                                    inks.chevron = icons.on(active, wash, None);
                                }
                                #[cfg(test)]
                                crate::window::glass::record_chevron(*index, inks.chevron);
                                paint_svg(chevron, at, inks.chevron, window, cx);
                            }
                            if *clip != Clip::None {
                                let x = geometry.clip_x();
                                let at = Bounds::new(
                                    point(left + px(x), top + px((self.band - CLIP) / 2. - 1.)),
                                    size(px(CLIP), px(CLIP)),
                                );
                                let glyph = if *clip == Clip::Cut {
                                    SCISSORS_SVG
                                } else {
                                    COPY_SVG
                                };
                                let ink = inks.clip;
                                #[cfg(test)]
                                crate::window::glass::record_clipboard_mark(*index, glyph.0, ink);
                                paint_svg(glyph, at, ink, window, cx);
                            }
                        },
                    );
                    if let Some(caption) = caption {
                        let ink = if focus.marked(view.slot, *index) {
                            palette.selection.ink
                        } else {
                            producers::drop_caption(palette.accent, window, cx)
                        };
                        #[cfg(test)]
                        crate::window::glass::record_drop_caption(ink);
                        paint_line(
                            caption,
                            bounds.right() - px(metrics.pad) - caption.line().width,
                            top,
                            self.band,
                            ink,
                            window,
                        );
                    }
                }
            });
            paint.painted_pictures.set(pictures_painted);
            if let Some(x) = view.divider_x() {
                let at = point(bounds.origin.x + px(x - view.x), bounds.origin.y);
                window.paint_quad(fill(
                    Bounds::new(at, size(px(DIVIDER), bounds.size.height)),
                    theme.rule(palette.foreground, crate::columns::paint::HAIR),
                ));
            }
        });
    }
}

fn name_ink(
    palette: &Palette,
    ordinary: Hsla,
    shade: bool,
    dim: bool,
    window: &Window,
    cx: &App,
) -> Hsla {
    use crate::{palette::color, window::glass::producers};
    use flea::theme::ratio;

    let ordinary = producers::text_ink(ordinary, window, cx);
    if !shade {
        return ordinary;
    }
    let hidden = producers::listing_hidden_name(palette.muted, palette.background, window, cx);
    if dim {
        let ground = color(palette.background).quantized();
        let contrast = |ink| ratio(color(ink).over(ground).quantized(), ground);
        if contrast(ordinary) <= contrast(hidden) {
            return ordinary;
        }
    }
    hidden
}

#[cfg(test)]
#[path = "name_ink_tests.rs"]
mod name_ink_tests;
