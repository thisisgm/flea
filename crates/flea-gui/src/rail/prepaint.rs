//! Prepaint text preparation and scroll reveal for laid-out rail rows.
use super::{layout, RailMetrics, Ready, *};

impl Laid {
    /// What a refresh leaves of this frame: no targets, only its scroll range and the box the cursor stood in.
    pub(crate) fn outdated(&self) -> Self {
        Self {
            height: self.height,
            content_height: self.content_height,
            cursor_y: self.cursor_y,
            cursor_height: self.cursor_height,
            ..Self::default()
        }
    }

    /// How much of the cursor's box stands inside the viewport.
    fn cursor_shown(&self) -> f32 {
        self.cursor_y.map_or(0., |top| {
            ((top + self.cursor_height).min(self.height) - top.max(0.)).max(0.)
        })
    }
}

impl RailElement {
    pub(in super::super) fn prepaint_rows(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Ready {
        let theme = crate::window::glass::producers::chrome_theme(window, cx);
        let palette = rail_palette(&window.text_style(), theme);
        let metrics = RailMetrics::for_typeface(&self.typeface);
        let mut model = self.model.borrow_mut();
        let folding = model
            .folds
            .advance(cx.background_executor().now(), cx.reduce_motion());
        if folding {
            window.request_animation_frame();
        }
        let mut cache = std::mem::take(&mut model.cache);
        let original_scroll = model.scroll;
        let mut laid = layout(
            &model.sections,
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
            &self.typeface,
            &self.detail_face,
            &model,
            window,
            &mut cache,
        );
        // A refresh may move the held heading, but never out of the view it had.
        let last = self.laid.borrow();
        model.reveal_cursor |= !last.painted
            && !model.folds.anchored
            && model.heading_cursor.is_some()
            && laid.cursor_shown() < last.cursor_shown();
        drop(last);
        if let Some(top) = laid.cursor_y.filter(|_| model.reveal_cursor) {
            let ch = if laid.cursor_height > 0. {
                laid.cursor_height
            } else {
                metrics.row
            };
            if top < 0. {
                model.scroll = (model.scroll + top).max(0.);
            } else if top + ch > laid.height {
                let inset = metrics.top.min((laid.height - ch).max(0.));
                model.scroll += top + ch + inset - laid.height;
            }
        }
        // Right can select a row before it has any height. Reapply the request
        // through the final frame, when the full scroll range is available.
        model.reveal_cursor &= folding;
        model.folds.anchored &= folding;
        model.scroll = model
            .scroll
            .min((laid.content_height - laid.height).max(0.));
        if model.scroll != original_scroll {
            laid = layout(
                &model.sections,
                (f32::from(bounds.size.width), f32::from(bounds.size.height)),
                &self.typeface,
                &self.detail_face,
                &model,
                window,
                &mut cache,
            );
        }
        let (dx, dy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        for header in &mut laid.headers {
            header.hit.x += dx;
            header.hit.y += dy;
            header.rect.x += dx;
            header.rect.y += dy;
            if let Some(add) = &mut header.add {
                add.x += dx;
                add.y += dy;
            }
        }
        for row in laid
            .rows
            .iter_mut()
            .chain(laid.transient.iter_mut().map(|(r, _)| r))
        {
            row.rect.x += dx;
            row.rect.y += dy;
            row.label_rect.x += dx;
            row.label_rect.y += dy;
            row.detail_rect.x += dx;
            row.detail_rect.y += dy;
            row.indicator_rect.x += dx;
            row.indicator_rect.y += dy;
            if let Some(editor) = &mut row.editor {
                editor.x += dx;
                editor.y += dy;
            }
            if let Some(usage) = &mut row.usage {
                usage.shift(dx, dy);
            }
        }
        let headers = laid
            .headers
            .iter()
            .map(|h| {
                cache.get(
                    &h.text,
                    self.typeface.caption,
                    h.available,
                    h.tracking,
                    &self.typeface,
                    window,
                )
            })
            .collect();
        let labels: Vec<Rc<text::Prepared>> = laid
            .rows
            .iter()
            .chain(laid.transient.iter().map(|(r, _)| r))
            .map(|row| {
                if model.renaming == Some(row.index) {
                    cache.get(
                        &model.editor.text,
                        self.typeface.body,
                        f32::INFINITY,
                        0.,
                        &self.typeface,
                        window,
                    )
                } else {
                    cache.get(
                        &row.label,
                        self.typeface.body,
                        row.label_width,
                        0.,
                        &self.typeface,
                        window,
                    )
                }
            })
            .collect();
        model.editor_line = model
            .renaming
            .and_then(|index| laid.rows.iter().position(|row| row.index == index))
            .map(|at| Rc::clone(&labels[at]));
        if let Some(rect) = model
            .renaming
            .and_then(|index| laid.row(index))
            .and_then(|row| row.editor)
        {
            let room = (rect.width - 8.).max(0.);
            let caret = model.editor_x(model.editor.cursor());
            if caret - model.editor_scroll > room {
                model.editor_scroll = caret - room;
            } else if caret < model.editor_scroll {
                model.editor_scroll = caret;
            }
        }
        let details = laid
            .rows
            .iter_mut()
            .chain(laid.transient.iter_mut().map(|(r, _)| r))
            .map(|row| {
                let ink = super::paint::detail_ink(&model, row.index, &palette);
                row.detail_color = Some(ink);
                cache.get(
                    &row.detail,
                    self.detail_face.caption,
                    laid.width,
                    0.,
                    &self.detail_face,
                    window,
                )
            })
            .collect();
        let usage_labels = laid
            .rows
            .iter()
            .chain(laid.transient.iter().map(|(r, _)| r))
            .map(|row| {
                row.usage
                    .as_ref()
                    .filter(|u| u.label_rect.is_some())
                    .map(|u| {
                        cache.get(
                            &u.label,
                            self.detail_face.caption,
                            laid.width,
                            0.,
                            &self.detail_face,
                            window,
                        )
                    })
            })
            .collect();
        let digit_face = Typeface {
            font: gpui::Font {
                weight: gpui::FontWeight::BOLD,
                ..self.typeface.font.clone()
            },
            ..self.typeface.clone()
        };
        let digits = laid
            .rows
            .iter()
            .chain(laid.transient.iter().map(|(r, _)| r))
            .map(|row| match row.mark {
                RowMark::Tag(tag) if tag.fill.is_none() => {
                    Some(cache.get(tag.digit, px(10.), TAG, 0., &digit_face, window))
                }
                _ => None,
            })
            .collect();
        cache.bound(((laid.height / metrics.row).ceil() as usize + 2) * 12);
        model.cache = cache;
        model.folds.shown = Some(laid.spacing);
        *self.laid.borrow_mut() = laid;
        Ready {
            palette,
            headers,
            labels,
            details,
            usage_labels,
            digits,
        }
    }
}
