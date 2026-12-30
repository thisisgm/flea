//! Command Palette view: search input, fuzzy-highlighted rows, categories, keycaps, and navigation.
use super::super::marks::{match_bytes, paint_bidi_wash, washed_runs};
pub(super) use super::palette_layout::{keycap_ink, match_wash, palette_rows};
use super::palette_layout::{Layout, INSET};
use super::{Ink, SheetView, GAP};
use crate::controls::{control_radius, Radius};
use crate::g2::settings_pages::sheet::{Hover, Sheet};
use crate::palette::{color, on_ground};
use gpui::{
    canvas, div, prelude::*, px, Context, Div, Hsla, Role, SharedString, Stateful, TextLayout,
    Window,
};
use std::ops::Range;

// Paint RTL decorations from the measured glyph spans. Their x positions need not increase
// in the order the text painter visits them.
fn rtl_match_wash(layout: TextLayout, ranges: Vec<Range<usize>>, wash: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let Some(line) = layout.line_layout_for_index(0) else {
                return;
            };
            let displayed = layout.text();
            // Truncation leaves source byte offsets intact before the ellipsis.
            let end = displayed.trim_end_matches('\u{2026}').len();
            let mut bounds = layout.bounds();
            bounds.size.height = layout.line_height();
            let matches = |byte| {
                let next = ranges.partition_point(|range| range.end <= byte);
                byte < end && ranges.get(next).is_some_and(|range| range.contains(&byte))
            };
            paint_bidi_wash(&line.unwrapped_layout, bounds, wash, matches, window);
        },
    )
    .absolute()
    .inset_0()
}

impl SheetView {
    fn palette_keycaps(
        &self,
        keys: &str,
        key_runs: &[(usize, usize)],
        disabled: bool,
        ink: &Ink,
    ) -> Option<Div> {
        if keys.is_empty() {
            return None;
        }
        let radius = control_radius(self.corner, Radius::Keycap);
        let chip_ink = keycap_ink(ink, disabled, !key_runs.is_empty());
        let matched = on_ground(chip_ink.text, color(chip_ink.wash).quantized(), 4.65);
        let mut row = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .whitespace_nowrap();
        let (stripped, mut offset) = match keys.strip_prefix('\u{2066}') {
            Some(rest) => (rest.strip_suffix('\u{2069}').unwrap_or(rest), 1usize),
            None => (keys, 0usize),
        };
        for (index, alt) in stripped.split(" / ").enumerate() {
            if index > 0 {
                row = row.child(
                    div()
                        .text_color(if disabled {
                            ink.controls.disabled_ink
                        } else {
                            ink.muted
                        })
                        .child("/"),
                );
            }
            let len = alt.chars().count();
            let local: Vec<(usize, usize)> = key_runs
                .iter()
                .filter_map(|&(start, rlen)| {
                    let left = start.max(offset);
                    let right = (start + rlen).min(offset + len);
                    (left < right).then(|| (left - offset, right - left))
                })
                .collect();
            let chip = div()
                .h(px((f32::from(self.typeface.caption) + 7.).max(20.)))
                .px(px(5.))
                .flex()
                .items_center()
                .bg(chip_ink.fill)
                .border_1()
                .border_color(chip_ink.border)
                .rounded(px(radius))
                .text_color(chip_ink.text);
            let text = washed_runs(alt, match_bytes(alt, &local), chip_ink.wash, matched);
            let chip = if local.is_empty() {
                chip.child(text)
            } else {
                let line = self.typeface.caption + px(1.);
                let inset = div().h(line).line_height(line).overflow_hidden();
                chip.child(inset.child(text))
            };
            row = row.child(chip);
            offset += len + 3;
        }
        Some(row)
    }

    /// Renders fuzzy-ranked or grouped Command Palette rows with right-aligned live keycaps.
    pub(super) fn palette_results(
        &self,
        layout: &Layout,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let catalog = &self.sheet.catalog;
        let row_height = layout.row;
        let hover_on = crate::list::hover_wash::HoverWash::on(cx);
        let window_active = window.is_window_active();
        let [normal, preview, selected] = palette_rows(ink);
        let mut top = 0.;
        let scroll = self.sheet.scroll;
        let mut list = div().h(px(layout.content));
        let foot = scroll + layout.body;
        let visible = |top| top + row_height > scroll && top < foot;
        let total = self.sheet.ranked.len();
        let mut visible_count = 0usize;
        let mut active_child = None;
        for (index, row) in self.sheet.ranked.iter().enumerate() {
            if let Some(head_key) = self.sheet.palette_head(index) {
                if visible(top) {
                    list = list.child(
                        self.heading(head_key, ink)
                            .absolute()
                            .top(px(top))
                            .left_0()
                            .right_0()
                            .h(px(row_height))
                            .line_height(px(16. * layout.heading_scale))
                            .pb(px(4. * layout.heading_scale))
                            .px(px(INSET))
                            .when(cfg!(test) && index == 0, |head| {
                                head.on_children_prepainted(
                                    self.probe.first_child("palette-heading-ink"),
                                )
                            })
                            .debug_selector(move || format!("palette-heading-{index}")),
                    );
                }
                top += row_height;
            }
            let row_top = top;
            top += row_height;
            if !visible(row_top) {
                continue;
            }
            let lifted = index == self.sheet.cursor && self.sheet.browsed;
            let over = self.sheet.hover == Some(Hover::Result(index));
            let base_ink = if lifted {
                &selected
            } else if over && hover_on {
                &preview
            } else {
                &normal
            };
            let label = row.label.resolve(catalog);
            let keys = self.sheet.result_keys(index);
            let (label_runs, key_runs) = self.sheet.palette_highlight(index);
            let place = row.where_.resolve(catalog);
            let reason = row.reason.resolve(catalog);
            let disabled_ink = base_ink.controls.disabled_ink;
            let leaf = |color| if row.disabled { disabled_ink } else { color };
            let label_ink = leaf(base_ink.foreground);
            let wash = match_wash(base_ink.surface, base_ink.accent);
            let matched = on_ground(label_ink, color(wash).quantized(), 4.65);
            let rtl = !label_runs.is_empty()
                && label.chars().any(|letter| {
                    matches!(
                        unicode_bidi::bidi_class(letter),
                        unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL
                    )
                });
            let ranges = match_bytes(&label, label_runs);
            let (shaped, bidi_ranges) = if rtl {
                let ranges: Vec<_> = ranges.collect();
                let shaped = washed_runs(&label, ranges.iter().cloned(), wash.opacity(0.), matched);
                (shaped, ranges)
            } else {
                (washed_runs(&label, ranges, wash, matched), Vec::new())
            };
            #[cfg(test)]
            if index == 0 {
                self.palette_label_layout
                    .replace(Some(shaped.layout().clone()));
            }
            let label_box = div().min_w_0().truncate().when(rtl, |box_| {
                box_.child(rtl_match_wash(shaped.layout().clone(), bidi_ranges, wash))
            });
            let mut wording = div()
                .debug_selector(move || format!("palette-label-{index}"))
                .flex_auto()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(4.))
                .whitespace_nowrap()
                .when(cfg!(test) && index == 0, |words| {
                    words.on_children_prepainted(self.probe.first_child("palette-label-ink"))
                })
                .text_color(label_ink)
                .child(label_box.child(shaped));
            let in_place =
                (!place.is_empty()).then(|| catalog.tr_args("settings.sheet.in", &[&place]));
            if let Some(in_place) = &in_place {
                wording = wording.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(leaf(base_ink.muted))
                        .child(SharedString::from(in_place.clone())),
                );
            }
            let identity = Sheet::palette_row_key(row);
            let aria_label = match &in_place {
                Some(in_place) => format!("{label} {in_place}"),
                None => label,
            };
            let plain_keys = keys.trim_matches(|ch| matches!(ch, '\u{2066}'..='\u{2069}'));
            let desc: Vec<&str> = [
                (row.disabled && !reason.is_empty()).then_some(reason.as_str()),
                (!plain_keys.is_empty()).then_some(plain_keys),
            ]
            .into_iter()
            .flatten()
            .collect();
            let description = desc.join(", ");
            if lifted {
                active_child = Some(visible_count);
            }
            visible_count += 1;
            let line = div()
                .id(SharedString::from(identity.clone()))
                .role(Role::ListItem)
                .aria_label(aria_label)
                .aria_selected(lifted)
                .aria_position_in_set(index + 1)
                .aria_size_of_set(total)
                .when(!plain_keys.is_empty(), |line| {
                    line.aria_keyshortcuts(plain_keys.to_owned())
                })
                .when(!description.is_empty(), |line| {
                    line.aria_description(description)
                })
                .debug_selector({
                    let action = if !row.action.is_empty() {
                        row.action.clone()
                    } else {
                        row.menu_action.clone()
                    };
                    move || format!("palette-action-{action}")
                })
                .h(px(row_height))
                .flex()
                .items_center()
                .gap(px(GAP))
                .px(px(INSET))
                .whitespace_nowrap()
                .text_color(label_ink);
            let line =
                crate::controls::focus_row(line, base_ink.controls, 0., lifted && window_active)
                    .absolute()
                    .top(px(row_top))
                    .left_0()
                    .right_0()
                    .when(lifted || (over && hover_on), |line| {
                        line.bg(base_ink.surface)
                    })
                    .when(cfg!(test) && lifted, |line| {
                        self.probe.attach(line, "palette-selected")
                    })
                    .on_hover(cx.listener(move |view, over: &bool, _, cx| {
                        if *over {
                            view.sheet.hover = Some(Hover::Result(index));
                        } else if view.sheet.hover == Some(Hover::Result(index)) {
                            view.sheet.hover = None;
                        }
                        cx.notify();
                    }))
                    .when(row.disabled, |line| {
                        line.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                    })
                    .when(!row.disabled, |line| {
                        line.on_click(cx.listener(move |view, _, _, cx| {
                            if view
                                .sheet
                                .ranked
                                .get(index)
                                .is_some_and(|row| Sheet::palette_row_key(row) == identity)
                            {
                                view.sheet.click(index);
                                view.flush(cx);
                            }
                        }))
                    })
                    .child(wording)
                    .when(row.disabled && !reason.is_empty(), |line| {
                        line.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .debug_selector(move || format!("palette-reason-{index}"))
                                .text_color(disabled_ink)
                                .child(SharedString::from(reason)),
                        )
                    })
                    .children(
                        self.palette_keycaps(keys, key_runs, row.disabled, base_ink)
                            .map(|caps| {
                                caps.debug_selector(move || format!("palette-keys-{index}"))
                            }),
                    );
            list = list.child(line);
        }
        if self.sheet.ranked.is_empty() {
            let none = catalog.tr_args("search.nothing_matches", &[&self.sheet.query]);
            list = list.child(
                div()
                    .h(px(row_height))
                    .flex_none()
                    .px(px(INSET))
                    .flex()
                    .items_center()
                    .text_color(ink.muted)
                    .child(
                        div()
                            .debug_selector(|| "palette-empty".into())
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(none)),
                    ),
            );
        }
        self.body(list, cx)
            .mx(px(-INSET))
            .id("palette-results")
            .role(Role::List)
            .a11y_synthetic_children(move |tree| {
                if let Some(pos) = active_child
                    && let Some(&id) = tree.parent_node().children().get(pos)
                {
                    tree.parent_node().set_active_descendant(id);
                }
            })
            .when(!self.sheet.ranked.is_empty(), |body| {
                body.track_focus(&self.results_focus)
            })
    }

    pub(super) fn palette_active_announcement(&self) -> String {
        if !self.sheet.browsed {
            return String::new();
        }
        let catalog = &self.sheet.catalog;
        let Some(row) = self.sheet.ranked.get(self.sheet.cursor) else {
            return catalog.tr_args("search.nothing_matches", &[&self.sheet.query]);
        };
        let label = row.label.resolve(catalog);
        let place = row.where_.resolve(catalog);
        let reason = row.reason.resolve(catalog);
        let keys = self
            .sheet
            .result_keys(self.sheet.cursor)
            .trim_matches(|ch| matches!(ch, '\u{2066}'..='\u{2069}'));
        let name = if place.is_empty() {
            label
        } else {
            format!(
                "{label} {}",
                catalog.tr_args("settings.sheet.in", &[&place])
            )
        };
        let parts: Vec<&str> = [
            Some(name.as_str()),
            (row.disabled && !reason.is_empty()).then_some(reason.as_str()),
            (!keys.is_empty()).then_some(keys),
        ]
        .into_iter()
        .flatten()
        .collect();
        parts.join(", ")
    }
}
