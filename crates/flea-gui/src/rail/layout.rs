//! Visible rail geometry, measured from prepared text before paint.
use super::*;

#[path = "spacing.rs"]
mod spacing;
pub(super) use spacing::Spacing;

#[cfg(test)]
#[path = "visual_geometry_tests.rs"]
mod visual_geometry_tests;

// HIG row text sits one logical pixel above the centred font box, independent of its icon and menu anchor.
pub(super) const ROW_TEXT_LIFT: f32 = 1.;

#[cfg(test)]
thread_local! {
    static LAYOUT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Lays out every heading and row once per paint and publishes the boxes the IPC readers answer with.
pub(super) fn layout(
    sections: &[DrawnSection],
    dimensions: (f32, f32),
    typeface: &Typeface,
    detail_face: &Typeface,
    model: &RowsModel,
    window: &Window,
    cache: &mut text::Cache,
) -> Laid {
    #[cfg(test)]
    LAYOUT_CALLS.with(|calls| calls.set(calls.get() + 1));
    let (width, height) = dimensions;
    let mut metrics = RailMetrics::for_typeface(typeface);
    let base = f32::from(typeface.base);
    let (extra_height, first_device_extra) = {
        let fit = usage::FitContext {
            metrics: &metrics,
            base,
            rail_width: width,
            detail_face,
            model,
        };
        let total = sections
            .iter()
            .flat_map(|s| &s.rows)
            .map(|r| usage::row_extra(&fit, r, window, cache))
            .sum();
        let first_device = sections
            .iter()
            .find(|s| {
                s.rows
                    .first()
                    .is_some_and(|r| r.group == flea::ui_logic_rail_places::rail::Group::Device)
            })
            .and_then(|s| s.rows.first())
            .map_or(0., |r| usage::row_extra(&fit, r, window, cache));
        (total, first_device)
    };
    spacing::fit_headings(
        &mut metrics,
        sections,
        height,
        extra_height,
        first_device_extra,
    );
    // The spacing once every fold has settled, and the spacing this frame draws on the way there.
    let settled = Spacing::of(&metrics);
    let glide = model.folds.glide();
    if let Some(glide) = glide {
        let shown = glide.spacing(settled);
        (metrics.top, metrics.panel_gap, metrics.heading) =
            (shown.top, shown.panel_gap, shown.heading);
    }
    let fit = usage::FitContext {
        metrics: &metrics,
        base,
        rail_width: width,
        detail_face,
        model,
    };
    let mut laid = Laid {
        painted: true,
        width,
        height,
        row_gap: metrics.gap,
        spacing: Spacing::of(&metrics),
        ..Laid::default()
    };
    let mut y = metrics.top;
    let mut settled_y = settled.top;
    let mut index = 0usize;
    for (slide, section) in sections.iter().enumerate() {
        let first = slide == 0;
        if section.heading.is_empty() {
            if !first {
                y += metrics.panel_gap;
                settled_y += settled.panel_gap;
            }
        } else {
            let settled_gap = if first {
                0.
            } else {
                let above = if glide.is_some() { settled_y } else { y };
                let first_row = metrics.row + first_device_extra;
                spacing::group_gap(&settled, section, height - above, first_row)
            };
            let group_gap = glide
                .filter(|_| !first)
                .map_or(settled_gap, |glide| glide.gap(slide, settled_gap));
            if !first && group_gap != metrics.panel_gap {
                laid.spacing.lead = Some((slide, group_gap));
            }
            let tracking = if section.caseless {
                0.
            } else {
                HEADING_TRACKING
            };
            let mut add = section.has_add.then(|| {
                let x = width - metrics.pad - metrics.slot;
                Rect::new(x, 0., metrics.slot, metrics.slot)
            });
            // The disclosure mark ends a gap before the plus and never inside its press box.
            let end = add.map_or(width - metrics.pad, |add| {
                (add.x - metrics.gap).min(add_hit(add).x)
            });
            let available = (end - metrics.pad - metrics.slot - metrics.gap).max(0.);
            let run = cache.get(
                &section.heading,
                typeface.caption,
                available,
                tracking,
                typeface,
                window,
            );
            // The board's heading pitch keeps both rounded font extents; row text is positioned independently.
            let text_height = run.ascent.ceil() + (run.height - run.ascent).ceil();
            let (top_padding, height) = if let Some(heading) = metrics.heading {
                (
                    group_gap + (heading - text_height) / 2.,
                    group_gap + heading,
                )
            } else {
                let lead = (f32::from(typeface.caption) * HEADING_LEAD).ceil() + group_gap;
                (lead, lead + text_height + metrics.gap)
            };
            let text_width = run.width.min(available);
            let rect = Rect::new(metrics.pad, y - model.scroll, text_width, height);
            if let Some(add) = &mut add {
                add.y = rect.y + top_padding + (text_height - metrics.slot) / 2.;
            }
            let bottom = rect.y + height;
            // The plate is a row high around the text, or less by the same amount above and below.
            let middle = top_padding + text_height / 2.;
            let above = middle + if first { metrics.top } else { 0. };
            let top = rect.y + middle - (metrics.row / 2.).min(above).min(height - middle);
            let hit = Rect::new(0., top, add.map_or(width, |a| add_hit(a).x), bottom - top);
            if model.heading_cursor == Some(slide) {
                laid.cursor_y = Some(top);
                laid.cursor_height = hit.height;
            }
            laid.headers.push(LaidHeader {
                section: slide,
                hit,
                visible: bottom > 0. && top < laid.height,
                // A turning mark starts from its folded shape.
                glyph: if model.folds.at(slide).is_some() || section.rows.is_empty() {
                    crate::locale_geometry::trailing_chevron(window.layout_mirrored())
                } else {
                    "chevron-down"
                },
                available,
                text: section.heading.to_string(),
                rect,
                top_padding,
                text_height,
                font_size: f32::from(typeface.caption),
                tracking,
                add,
            });
            y += rect.height;
            settled_y += rect.height - group_gap + settled_gap - metrics.heading.unwrap_or(0.)
                + settled.heading.unwrap_or(0.);
        }
        let fold = model.folds.at(slide);
        let outgoing = fold.and_then(|f| f.outgoing());
        let rows = &outgoing.unwrap_or(section).rows;
        let full = fold.map(|_| {
            rows.iter()
                .map(|row| metrics.row + usage::row_extra(&fit, row, window, cache))
                .sum::<f32>()
        });
        let end = fold
            .zip(full)
            .map(|(fold, full)| y + (full * fold.open).round());
        let rows_top = y;
        let first_index = index;
        index += section.rows.len();
        for (offset, row) in rows.iter().enumerate() {
            if end.is_some_and(|bottom| y >= bottom) {
                break;
            }
            // Outgoing rows have already left the producer's flat index space.
            let index = if outgoing.is_some() {
                usize::MAX
            } else {
                first_index + offset
            };
            let row_height = metrics.row + usage::row_extra(&fit, row, window, cache);
            let top = y - model.scroll;
            if Some(index) == model.cursor {
                laid.cursor_y = Some(top);
                laid.cursor_height = row_height;
            }
            if top + row_height <= 0. || top >= height {
                y += row_height;
                continue;
            }
            // SidebarRow.qml: a drop cue replaces the trailing detail and the slot, and reserves its caption's width.
            let cue = model
                .drop_target
                .as_ref()
                .filter(|(t, _)| *t == index)
                .map(|(_, l)| l.to_string());
            let dropbox = row.kind == flea::ui_logic_rail_places::rail::Kind::Dropbox;
            let plugin_state = row.kind == flea::ui_logic_rail_places::rail::Kind::PluginRow
                && row.mounted.is_some();
            let dot =
                cue.is_none() && !dropbox && (indicator_slot(row.group, row.kind) || plugin_state);
            // RailDetails: a drive size or usage ends on one x for every device row, the slot kept after it.
            let size = cue.is_none()
                && model.drive_size_shown
                && row.group == flea::ui_logic_rail_places::rail::Group::Device
                && !row.size.is_empty();
            let row_usage = cue
                .is_none()
                .then(|| usage::active_for_width(&fit, row, window, cache))
                .flatten();
            let slot_width = if dot || size || row_usage.is_some() {
                metrics.slot
            } else {
                0.
            };
            let detail = if let Some(cue) = cue {
                cue
            } else if row.kind == flea::ui_logic_rail_places::rail::Kind::Trash
                && model.trash_count_shown
                && model.trash_count > 0
            {
                model.trash_count.to_string()
            } else if size {
                row.size.to_string()
            } else if row_usage.is_some() {
                row.usage_label.to_string()
            } else {
                String::new()
            };
            let detail_run =
                cache.get(&detail, detail_face.caption, width, 0., detail_face, window);
            let detail_width = if detail.is_empty() {
                0.
            } else {
                detail_run.width
            };
            let slot_gap = if slot_width > 0. { metrics.gap } else { 0. };
            let detail_gap = if detail_width > 0. { metrics.gap } else { 0. };
            let detail_right = width - metrics.pad - slot_width - slot_gap;
            let right = detail_right - detail_width - detail_gap;
            let label_left =
                metrics.pad + metrics.icon * if dropbox { 1.18 } else { 1. } + metrics.gap;
            let label_width = (right - label_left).max(0.);
            let label_run = cache.get(&row.label, typeface.body, label_width, 0., typeface, window);
            let (needs, label_height) = (label_run.width, label_run.height);
            let (label_y, detail_y, laid_usage) = if let Some(u) = row_usage {
                let label_slot = if size {
                    usage::UsageLabelSlot::BelowSize
                } else {
                    usage::UsageLabelSlot::Inline
                };
                let (ly, dy, bar) = usage::layout_bar(
                    &usage::BarInput {
                        usage: u,
                        usage_label: row.usage_label.as_ref(),
                        base,
                        top,
                        row_height,
                        nominal_row: metrics.row,
                        label_left,
                        label_width,
                        label_height,
                        detail_right,
                        detail_height: detail_run.height,
                        label_slot,
                        gap: metrics.gap,
                        rail_width: width,
                        detail_face,
                    },
                    window,
                    cache,
                );
                (ly, dy, Some(bar))
            } else {
                (
                    top + (metrics.row - label_height) / 2. - ROW_TEXT_LIFT,
                    top + (metrics.row - detail_run.height) / 2. - ROW_TEXT_LIFT,
                    None,
                )
            };
            let label_rect = Rect::new(label_left, label_y, label_width, label_height);
            let detail_rect = Rect::new(
                detail_right - detail_width,
                detail_y,
                detail_width,
                detail_run.height,
            );
            let indicator_y = if laid_usage.is_some() {
                label_y + (label_height - metrics.slot) / 2. + ROW_TEXT_LIFT
            } else {
                top + (row_height - metrics.slot) / 2.
            };
            let indicator_rect = Rect::new(
                width - metrics.pad - slot_width,
                indicator_y,
                slot_width,
                metrics.slot,
            );
            let editor = (model.renaming == Some(index))
                .then(|| Rect::new(label_left, top + 3., label_width, metrics.row - 6.));
            let painted = LaidRow {
                index,
                label: row.label.to_string(),
                rect: Rect::new(0., top, width, row_height),
                label_rect,
                detail_rect,
                indicator_rect,
                indicator_visible: dot && row.glyph != "lock",
                eject: dot && row.releasable,
                label_width,
                label_needs: needs,
                elided: needs > label_width,
                detail,
                detail_color: None,
                detail_width,
                font_size: f32::from(typeface.caption),
                glyph: row.glyph,
                owned: row.owned.clone(),
                mark: row.mark,
                error: row.error.is_some(),
                mounted: row.mounted,
                editor,
                usage: laid_usage,
            };
            if let Some(bottom) = end
                && (outgoing.is_some() || bottom < y + row_height)
            {
                laid.transient.push((painted, (bottom - y).min(row_height)));
            } else {
                laid.rows.push(painted);
            }
            y += row_height;
        }
        if let Some(bottom) = end {
            y = bottom;
        }
        if outgoing.is_none() {
            settled_y += full.unwrap_or(y - rows_top);
        }
    }
    laid.content_height = y + metrics.top;
    laid
}

#[path = "prepaint.rs"]
mod prepaint;
