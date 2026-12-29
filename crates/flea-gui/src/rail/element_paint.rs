//! Draws the prepared rail rows.
use super::*;

#[cfg(test)]
#[path = "heading_plate_tests.rs"]
pub(super) mod heading_plate_tests;

impl RailElement {
    pub(super) fn paint_rows(
        &self,
        bounds: Bounds<Pixels>,
        ready: &mut Ready,
        window: &mut Window,
        cx: &mut App,
    ) {
        let palette = ready.palette;
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let mut grounds = rail_palette(&window.text_style(), theme);
        grounds.background = crate::window::glass::producers::color(
            crate::window::glass::producers::Producer::Rail,
            grounds.background,
            window,
            cx,
        );
        #[cfg(test)]
        {
            self.laid.borrow_mut().palette = Some(palette);
        }
        let metrics = RailMetrics::for_typeface(&self.typeface);
        let model = self.model.borrow();
        let keyboard = model.focused
            && !model.pointer_focus
            && !model.menu_open
            && !model.focus_blocked
            && model.renaming.is_none()
            && window.is_window_active()
            && !cx.has_active_drag();
        let hover_wash = crate::list::hover_wash::HoverWash::on(cx);
        let laid = self.laid.borrow();
        self.attach_rename(&model, &laid, bounds, window, cx);
        crate::window::glass::producers::paint(
            crate::window::glass::producers::Producer::Rail,
            bounds,
            palette.background,
            window,
            cx,
        );
        let hairline = crate::list::Metrics::for_typeface(&self.typeface).hairline;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (header, text) in laid.headers.iter().zip(&ready.headers) {
                if !header.visible {
                    continue;
                }
                let expandable = self.producer.read(cx).expandable(header.section);
                let focused =
                    expandable && keyboard && model.heading_cursor == Some(header.section);
                // The cursor's wash would leave the quiet ink too faint, as on a focused row.
                let ink = if focused {
                    palette.controls.bright
                } else {
                    heading_ink(&palette)
                };
                if expandable {
                    let plate = header.plate(laid.width);
                    let plate = super::paint::beside_divider(plate, hairline, window);
                    if focused {
                        crate::controls::paint_cursor(
                            plate,
                            grounds.background,
                            grounds.controls.fg.opacity(crate::controls::CURSOR),
                            grounds.controls,
                            true,
                            model.corner,
                            window,
                        );
                    } else if hover_wash
                        && !model.focus_blocked
                        && !model.menu_open
                        && model.heading_hovered == Some(header.section)
                        && box_of(header.hit).contains(&window.mouse_position())
                        && !cx.has_active_drag()
                    {
                        window.paint_quad(fill(
                            plate,
                            grounds.controls.fg.opacity(crate::list::HOVER),
                        ));
                    }
                    let fold = model.folds.at(header.section);
                    let slot = box_of(header.chevron(&metrics));
                    if !model.cover.hides(slot)
                        && let Some((key, data)) =
                            crate::g2::settings_pages::glyphs::svg(header.glyph)
                    {
                        #[cfg(test)]
                        heading_plate_tests::inked(ink);
                        let _ = window.paint_svg(
                            slot,
                            key,
                            Some(data),
                            fold.map_or_else(TransformationMatrix::unit, |f| {
                                folds::chevron_rotation(slot, f.open, window)
                            }),
                            ink,
                            cx,
                        );
                    }
                }
                let bounds = box_of(header.text_slot(&metrics));
                #[cfg(test)]
                heading_plate_tests::inked(ink);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    text.paint(
                        header.rect.x,
                        header.rect.y + header.top_padding,
                        header.text_height,
                        ink,
                        window,
                    );
                });
                if let Some(add) = header.add {
                    if !model.cover.hides(box_of(add)) {
                        super::add::paint_add(add, ink, window);
                    }
                    self.listen_add(add, window);
                }
            }
            let mut paint_row = |at: usize, row: &LaidRow, window: &mut Window| {
                if row.rect.y + row.rect.height <= f32::from(bounds.top())
                    || row.rect.y >= f32::from(bounds.bottom())
                {
                    return;
                }
                // SidebarRow.qml held: the favourite under its reorder drag ghosts at the disabled opacity.
                let held = model
                    .reorder
                    .is_some_and(|held| held.start_y.is_some() && held.row == row.index);
                let palette = if held {
                    super::paint::ghost(palette)
                } else {
                    palette
                };
                let grounds = if held {
                    super::paint::ghost(grounds)
                } else {
                    grounds
                };
                super::paint::paint_ground(
                    row,
                    &model,
                    &grounds,
                    hairline,
                    (hover_wash, keyboard),
                    window,
                );
                if !model.cover.hides(super::paint::mark_slot(row, &metrics)) {
                    super::paint::paint_mark(
                        row,
                        &palette,
                        ready.digits[at].as_deref(),
                        &metrics,
                        window,
                        cx,
                    );
                }
                let label = &ready.labels[at];
                let rect = row.editor.unwrap_or(row.label_rect);
                if row.editor.is_some() {
                    crate::controls::paint_field(
                        box_of(rect),
                        palette.controls,
                        model.corner,
                        model.focused && !model.menu_open && !model.focus_blocked,
                        false,
                        window,
                    );
                }
                let origin = if row.editor.is_some() {
                    rect.x + 4. - model.editor_scroll
                } else {
                    rect.x
                };
                let paint_label = |window: &mut Window| {
                    window.with_content_mask(
                        Some(ContentMask {
                            bounds: box_of(rect),
                        }),
                        |window| {
                            let ink = if keyboard && model.cursor == Some(row.index) && !row.error {
                                palette.controls.bright
                            } else {
                                super::label_ink(row.error, &palette)
                            };
                            let editing = row.editor.is_some();
                            let selected =
                                (editing && !model.editor.selected.is_empty()).then(|| {
                                    let from = origin + model.editor_x(model.editor.selected.start);
                                    let to = origin + model.editor_x(model.editor.selected.end);
                                    Rect::new(from, rect.y + 2., to - from, rect.height - 4.)
                                });
                            if let Some(range) = selected {
                                label.paint(origin, rect.y, rect.height, ink, window);
                                let plate = box_of(range);
                                window.paint_quad(fill(plate, palette.controls.focus));
                                window.with_content_mask(
                                    Some(ContentMask { bounds: plate }),
                                    |window| {
                                        label.paint(
                                            origin,
                                            rect.y,
                                            rect.height,
                                            palette.controls.on_accent,
                                            window,
                                        );
                                    },
                                );
                            } else {
                                if editing {
                                    let from = origin + model.editor_x(model.editor.selected.start);
                                    window.paint_quad(fill(
                                        box_of(Rect::new(from, rect.y + 3., 1., rect.height - 6.)),
                                        palette.foreground,
                                    ));
                                }
                                label.paint(origin, rect.y, rect.height, ink, window);
                            }
                            if editing && let Some(marked) = &model.editor.marked {
                                let from = origin + model.editor_x(marked.start);
                                let to = origin + model.editor_x(marked.end);
                                window.paint_quad(fill(
                                    box_of(Rect::new(
                                        from,
                                        rect.y + rect.height - 3.,
                                        to - from,
                                        1.,
                                    )),
                                    palette.foreground,
                                ));
                            }
                        },
                    )
                };
                // The editor's name, wash and caret keep their order in a mirrored window.
                if row.editor.is_some() {
                    window.with_unmirrored(box_of(rect), paint_label);
                } else {
                    paint_label(window);
                }
                let detail_ink = super::paint::detail_ink(&model, row.index, &palette);
                ready.details[at].paint(
                    row.detail_rect.x,
                    row.detail_rect.y,
                    row.detail_rect.height,
                    detail_ink,
                    window,
                );
                if let Some(usage) = &row.usage {
                    super::usage::paint_usage(
                        usage,
                        ready.usage_labels[at].as_deref(),
                        &palette,
                        detail_ink,
                        window,
                    );
                }
                let slot = !model.cover.hides(box_of(row.indicator_rect));
                if row.eject && slot {
                    super::paint::paint_eject(row, &model, &palette, window, cx);
                } else if !row.eject && row.indicator_visible && slot {
                    super::paint::paint_mount_square(
                        row.mounted != Some(false),
                        Bounds::new(
                            point(
                                px(row.indicator_rect.x
                                    + (row.indicator_rect.width - metrics.dot) / 2.),
                                px(row.indicator_rect.y
                                    + (row.indicator_rect.height - metrics.dot) / 2.),
                            ),
                            size(px(metrics.dot), px(metrics.dot)),
                        ),
                        window,
                        cx,
                    );
                }
            };
            for (at, row) in laid.rows.iter().enumerate() {
                paint_row(at, row, window);
            }
            for (at, (row, height)) in laid.transient.iter().enumerate() {
                let bounds = box_of(Rect {
                    height: *height,
                    ..row.rect
                });
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint_row(laid.rows.len() + at, row, window);
                });
            }
            // Sidebar.qml's reorder bar: Theme.accentEdge hairlines over the boundary, one in the row above.
            if let Some((at, below)) = model.reorder.and_then(|held| held.boundary())
                && let Some(row) = laid.row(at)
            {
                let hairline = crate::list::Metrics::for_typeface(&self.typeface).hairline;
                let y = row.rect.y + if below { row.rect.height } else { 0. } - hairline;
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left(), px(y)),
                        size(bounds.size.width, px(super::paint::ACCENT_EDGE * hairline)),
                    ),
                    palette.accent,
                ));
            }
        });
        // Divider.qml: the fixed hairline overlays the rail's inside right edge after its rows.
        let hairline = crate::list::Metrics::for_typeface(&self.typeface)
            .hairline
            .min(f32::from(bounds.size.width));
        if hairline > 0. {
            // The hair's left edge snaps to a device pixel so a fractional scale never smears it over two.
            let scale = window.scale_factor();
            let right = f32::from(bounds.right());
            let left = ((right - hairline) * scale).round() / scale;
            window.paint_quad(fill(
                Bounds::new(
                    point(px(left), bounds.top()),
                    size(px(right - left), bounds.size.height),
                ),
                theme.rule(palette.foreground, crate::list::HAIRLINE),
            ));
        }
    }
}
