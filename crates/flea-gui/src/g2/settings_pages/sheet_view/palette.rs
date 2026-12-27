//! Command Palette view: search input, fuzzy-highlighted rows, categories, keycaps, and navigation.
use super::super::marks::washed_runs;
use super::palette_layout::{Layout, INSET};
use super::{Ink, SheetView, GAP};
use crate::controls::{control_radius, Radius};
use crate::g2::settings_pages::sheet::{Hover, Sheet};
use crate::palette::{color, on_ground};
use gpui::{
    canvas, div, fill, point, prelude::*, px, size, Bounds, Context, Div, GlyphRun, Hsla, Role,
    SharedString, Stateful, TextLayout, Window,
};
use std::rc::Rc;

pub(super) fn palette_rows(ink: &Ink) -> [Ink; 3] {
    [(0., 1.), (0.065, 1.22), (0.15, 1.42)]
        .map(|(tint, separation)| palette_row(ink, tint, separation))
}

fn palette_row(ink: &Ink, tint: f32, separation: f64) -> Ink {
    let surface = on_ground(
        ink.surface.blend(ink.accent.opacity(tint)),
        color(ink.surface).quantized(),
        separation,
    );
    let ground = color(surface).quantized();
    let foreground = on_ground(ink.foreground, ground, 7.1);
    Ink {
        surface,
        foreground,
        muted: on_ground(ink.muted, ground, 5.6),
        controls: crate::controls::Colors {
            disabled_ink: on_ground(ink.controls.disabled_ink, ground, 4.65),
            focus: on_ground(ink.controls.focus, ground, 3.15),
            ..ink.controls
        },
        ..*ink
    }
}

pub(super) fn match_wash(surface: Hsla, accent: Hsla) -> Hsla {
    on_ground(
        surface.blend(accent.opacity(0.22)),
        color(surface).quantized(),
        1.38,
    )
}

pub(super) struct KeycapInk {
    pub(super) fill: Hsla,
    pub(super) border: Hsla,
    pub(super) text: Hsla,
    pub(super) wash: Hsla,
}

pub(super) fn keycap_ink(ink: &Ink, disabled: bool, matched: bool) -> KeycapInk {
    let (tint, text) = if disabled {
        (0.03, ink.controls.disabled_ink)
    } else if matched {
        (0.06, ink.foreground)
    } else {
        (0.06, ink.muted)
    };
    let fill = ink.surface.blend(ink.foreground.opacity(tint));
    let ground = color(fill).quantized();
    let border = on_ground(ink.muted_frame, color(ink.surface).quantized(), 3.15);
    KeycapInk {
        fill,
        border: on_ground(border, ground, 3.15),
        text: on_ground(text, ground, if disabled { 4.65 } else { 5.6 }),
        wash: match_wash(fill, ink.accent),
    }
}

// Paint RTL decorations from the measured glyph spans. Their x positions need not increase
// in the order the text painter visits them.
fn rtl_match_wash(layout: TextLayout, runs: Vec<(usize, usize)>, wash: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let Some(line) = layout.line_layout_for_index(0) else {
                return;
            };
            let mut bounds = layout.bounds();
            bounds.size.width = line.unwrapped_layout.width;
            let line = crate::path::field::Line {
                run: Some(Rc::new(GlyphRun::new(line.unwrapped_layout.clone()))),
                ..Default::default()
            };
            let displayed = layout.text();
            let text = displayed.trim_end_matches('\u{2026}');
            let byte = |at| text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
            window.with_unmirrored(bounds, |window| {
                for &(start, len) in &runs {
                    let (from, to) = line.span(&(byte(start)..byte(start + len)));
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left() + from, bounds.top()),
                            size(to - from, layout.line_height()),
                        ),
                        wash,
                    ));
                }
            });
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
            let text = washed_runs(alt, &local, chip_ink.wash, matched);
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
            let shaped = washed_runs(
                &label,
                label_runs,
                if rtl { wash.opacity(0.) } else { wash },
                matched,
            );
            #[cfg(test)]
            if index == 0 {
                self.palette_label_layout
                    .replace(Some(shaped.layout().clone()));
            }
            let label_box = div().min_w_0().truncate().when(rtl, |box_| {
                box_.child(rtl_match_wash(
                    shaped.layout().clone(),
                    label_runs.to_vec(),
                    wash,
                ))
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
            if !place.is_empty() {
                wording = wording.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(leaf(base_ink.muted))
                        .child(SharedString::from(
                            catalog.tr_args("settings.sheet.in", &[&place]),
                        )),
                );
            }
            let identity = Sheet::palette_row_key(row);
            let line = div()
                .id(SharedString::from(identity.clone()))
                .role(Role::ListItem)
                .aria_label(label)
                .aria_selected(lifted)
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
                        line.aria_description(reason.clone())
                            .a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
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
            .when(!self.sheet.ranked.is_empty(), |body| {
                body.track_focus(&self.results_focus)
            })
    }
}
