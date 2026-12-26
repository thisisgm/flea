//! Command Palette view: search input, fuzzy-highlighted rows, categories, keycaps, and navigation.
use super::super::marks::washed_runs;
use super::palette_layout::{heading_height, Layout, INSET};
use super::results::result_ink;
use super::{Ink, SheetView, GAP};
use crate::g2::settings_pages::sheet::Hover;
use flea::ui_logic_settings_pages::sheet::Candidate;
use gpui::{div, prelude::*, px, Context, Div, Role, SharedString, Stateful, Window};

fn row_key(row: &Candidate) -> String {
    let target = match row.section {
        0 => &row.action,
        1 => &row.menu_action,
        2 => row
            .place
            .as_ref()
            .map_or("", |place| place.identity.as_str()),
        _ => &row.path,
    };
    format!("palette:{}:{target}", row.section)
}

impl SheetView {
    fn palette_keycaps(
        &self,
        keys: &str,
        key_runs: &[(usize, usize)],
        lifted: bool,
        disabled: bool,
        ink: &Ink,
    ) -> Option<Div> {
        if keys.is_empty() {
            return None;
        }
        let chip_radius = (self.corner / 2.).clamp(3., 5.);
        let chip_bg = ink.foreground.opacity(if disabled { 0.03 } else { 0.06 });
        let chip_ink = if disabled {
            ink.controls.disabled_ink
        } else if !key_runs.is_empty() {
            ink.foreground
        } else {
            ink.muted
        };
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
                row = row.child(div().text_color(ink.muted).child("/"));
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
                .bg(chip_bg)
                .border_1()
                .border_color(ink.hair)
                .rounded(px(chip_radius))
                .text_color(chip_ink)
                .child(washed_runs(alt, &local, lifted, ink.wash14));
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
        let [normal, preview, selected] = [0., 0.065, 0.15].map(|tint| result_ink(ink, tint));
        let mut top = 0.;
        let scroll = self.sheet.scroll;
        let mut list = div().flex().flex_col();

        let foot = scroll + layout.body;
        for (index, row) in self.sheet.ranked.iter().enumerate() {
            if let Some(head_key) = self.sheet.palette_head(index) {
                let height = heading_height(index);
                top += height;
                list = list.child(
                    self.heading(head_key, ink)
                        .h(px(height))
                        .pb(px(2.))
                        .px(px(INSET))
                        .when(cfg!(test) && index == 0, |head| {
                            head.on_children_prepainted(
                                self.probe.first_child("palette-heading-ink"),
                            )
                        })
                        .debug_selector(move || format!("palette-heading-{index}")),
                );
            }
            let hidden = top + row_height <= scroll || top >= foot;
            top += row_height;
            if hidden {
                list = list.child(
                    div()
                        .id(("palette-spacer", index))
                        .h(px(row_height))
                        .flex_none(),
                );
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
            let row_ink = Ink {
                foreground: leaf(base_ink.foreground),
                muted: leaf(base_ink.muted),
                ..*base_ink
            };
            let mut wording = div()
                .debug_selector(move || format!("palette-label-{index}"))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(4.))
                .whitespace_nowrap()
                .when(cfg!(test) && index == 0, |words| {
                    words.on_children_prepainted(self.probe.first_child("palette-label-ink"))
                })
                .text_color(row_ink.foreground)
                .child(washed_runs(&label, label_runs, lifted, row_ink.wash14));
            if !place.is_empty() {
                wording = wording.child(div().text_color(row_ink.muted).child(SharedString::from(
                    catalog.tr_args("settings.sheet.in", &[&place]),
                )));
            }
            let identity = row_key(row);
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
                .flex_none()
                .flex()
                .items_center()
                .gap(px(GAP))
                .px(px(INSET))
                .whitespace_nowrap()
                .text_color(row_ink.foreground);
            let line =
                crate::controls::focus_row(line, row_ink.controls, 0., lifted && window_active)
                    .when(lifted || (over && hover_on), |line| {
                        line.bg(row_ink.surface)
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
                                .is_some_and(|row| row_key(row) == identity)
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
                                .overflow_hidden()
                                .text_ellipsis()
                                .debug_selector(move || format!("palette-reason-{index}"))
                                .text_color(disabled_ink)
                                .child(SharedString::from(reason)),
                        )
                    })
                    .children(
                        self.palette_keycaps(keys, key_runs, lifted, row.disabled, &row_ink)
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
            .when(
                layout.scroll_limit - scroll > 1. && layout.body > 0.,
                |body| body.child(Self::fade(0, layout.body, 16_f32.min(layout.body), ink)),
            )
            .mx(px(-INSET))
            .id("palette-results")
            .role(Role::List)
            .when(!self.sheet.ranked.is_empty(), |body| {
                body.track_focus(&self.results_focus)
            })
    }
}
