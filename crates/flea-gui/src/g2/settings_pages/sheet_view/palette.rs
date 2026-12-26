//! Command Palette view: search input, fuzzy-highlighted rows, categories, keycaps, and navigation.
use super::super::marks::washed_runs;
use super::results::{advance_slot, result_ink};
use super::{
    result_heading, Ink, Measured, Request, SettingsView, SheetView, EDIT_ROW, GAP, PAD, ROW_PAD,
    SHEET_H,
};
use crate::g2::settings_pages::sheet::Hover;
use crate::window::input::modifiers as mask;
use flea::keys::{CONTROL, SHIFT};
use gpui::{div, prelude::*, px, Context, Div, KeyDownEvent, Role, SharedString, Stateful, Window};

const PAGE_STEP: i64 = 8;

impl SheetView {
    pub(super) fn sheet_title(&self) -> String {
        let key = if self.sheet.is_palette() {
            "palette.title"
        } else {
            "keys.action.keymapSheet"
        };
        self.sheet.catalog.tr(key)
    }

    /// Handles Command Palette navigation keys before text editing; returns true when consumed.
    pub(in crate::g2::settings_pages) fn palette_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sheet.is_palette() {
            return false;
        }
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let held = mask(window.modifiers()) | mask(stroke.modifiers);
        let composing = self.editor.entry.marked.is_some();
        if composing {
            return false;
        }
        // Toggle close on Ctrl+Shift+P.
        if held == (CONTROL | SHIFT) && key.eq_ignore_ascii_case("p") {
            if !event.is_held {
                self.sheet.requests.push(Request::Close);
                self.flush(cx);
            }
            return true;
        }
        if key == "escape" {
            self.sheet.requests.push(Request::Close);
            self.flush(cx);
            return true;
        }
        if held == CONTROL && key.eq_ignore_ascii_case("n") {
            self.sheet.step_palette(1);
            cx.notify();
            return true;
        }
        if held == CONTROL && key.eq_ignore_ascii_case("p") {
            self.sheet.step_palette(-1);
            cx.notify();
            return true;
        }
        if (held == 0 || held == SHIFT) && matches!(key, "tab" | "backtab") {
            window.focus(&self.focus, cx);
            cx.notify();
            return true;
        }
        if held == 0 {
            match key {
                "down" => {
                    self.sheet.step_palette(1);
                    cx.notify();
                    return true;
                }
                "up" => {
                    self.sheet.step_palette(-1);
                    cx.notify();
                    return true;
                }
                "pagedown" => {
                    self.sheet.page_palette(PAGE_STEP);
                    cx.notify();
                    return true;
                }
                "pageup" => {
                    self.sheet.page_palette(-PAGE_STEP);
                    cx.notify();
                    return true;
                }
                "enter" | "return" | "kp_enter" => {
                    if self.sheet.activate_palette() {
                        self.flush(cx);
                    }
                    return true;
                }
                "backspace" if self.sheet.query.is_empty() => {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    pub(super) fn search_field(&self, window: &Window, ink: &Ink, cx: &Context<Self>) -> Div {
        SettingsView::field(
            (self, cx.entity()),
            ink,
            self.corner,
            &self.typeface,
            super::super::geometry::Scale::default(),
            window,
            super::super::input_host::clear_button(
                div()
                    .id("sheet-query-clear")
                    .debug_selector(|| "sheet-query-clear".into()),
                self,
                cx,
                |view, cx| {
                    view.editor.clear();
                    view.sheet.query_changed(String::new());
                    cx.notify();
                },
            ),
        )
        .flex_none()
    }

    pub(super) fn palette_search_field(
        &self,
        window: &Window,
        ink: &Ink,
        cx: &Context<Self>,
    ) -> Div {
        let placeholder = self.sheet.catalog.tr("palette.placeholder");
        let empty = self.sheet.query.is_empty() && self.editor.entry.text.is_empty();
        let field = self.search_field(window, ink, cx);
        div()
            .relative()
            .flex_none()
            .child(field)
            .when(empty, |wrap| {
                wrap.child(
                    div()
                        .absolute()
                        .left(px(34.))
                        .right(px(32.))
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(self.typeface.body)
                        .text_color(ink.muted)
                        .child(SharedString::from(placeholder)),
                )
            })
    }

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
                .h(px(19.))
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
        measured: &Measured,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let catalog = &self.sheet.catalog;
        let row_height = EDIT_ROW;
        let hover_on = crate::list::hover_wash::HoverWash::on(cx);
        let window_active = window.is_window_active();
        let [normal, preview, selected] = [0., 0.065, 0.15].map(|tint| result_ink(ink, tint));
        let mut fade = 0.;
        let mut cut = None;
        let mut top = 0.;
        let scroll = self.sheet.scroll;
        let mut list = div().flex().flex_col();
        let mut count = 0usize;

        let foot = scroll + measured.body;
        for (index, row) in self.sheet.ranked.iter().enumerate() {
            if let Some(head_key) = self.sheet.palette_head(index) {
                advance_slot(
                    &mut top,
                    result_heading(index),
                    scroll,
                    foot,
                    &mut cut,
                    &mut fade,
                );
                list = list.child(
                    self.heading(head_key, ink)
                        .h(px(result_heading(index)))
                        .pb(px(6.))
                        .px(px(ROW_PAD))
                        .debug_selector(move || format!("palette-heading-{index}")),
                );
            }
            advance_slot(&mut top, row_height, scroll, foot, &mut cut, &mut fade);
            count += 1;
            if top < scroll || top > scroll + SHEET_H + row_height {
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
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_color(row_ink.foreground)
                .child(washed_runs(&label, label_runs, lifted, row_ink.wash14));
            if !place.is_empty() {
                wording = wording.child(div().text_color(row_ink.muted).child(SharedString::from(
                    format!(" {}", catalog.tr_args("settings.sheet.in", &[&place])),
                )));
            }
            let line = div()
                .id(("palette-result", index))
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
                .px(px(ROW_PAD))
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
                            view.sheet.click(index);
                            view.flush(cx);
                        }))
                    })
                    .child(wording)
                    .when(row.disabled && !reason.is_empty(), |line| {
                        line.child(
                            div()
                                .flex_none()
                                .text_color(disabled_ink)
                                .child(SharedString::from(reason)),
                        )
                    })
                    .children(self.palette_keycaps(keys, key_runs, lifted, row.disabled, &row_ink));
            list = list.child(line);
        }
        if count == 0 {
            let none = catalog.tr_args("search.nothing_matches", &[&self.sheet.query]);
            list = list.child(
                div()
                    .pt(px(19.))
                    .h(px(44.))
                    .px(px(ROW_PAD))
                    .flex()
                    .items_center()
                    .text_color(ink.muted)
                    .child(SharedString::from(none)),
            );
        }
        self.body_to(cut, list, cx)
            .when(measured.most - scroll > 1. && fade > 0., |body| {
                body.child(Self::fade(0, measured.body, fade, ink))
            })
            .mx(px(-PAD))
            .id("palette-results")
            .role(Role::List)
            .when(!self.sheet.ranked.is_empty(), |body| {
                body.track_focus(&self.results_focus)
            })
    }
}
