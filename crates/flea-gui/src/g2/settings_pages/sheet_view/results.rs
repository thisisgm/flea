use super::*;
use crate::palette::{color, on_ground};

pub(super) fn result_ink(ink: &Ink, tint: f32) -> Ink {
    let surface = ink.surface.blend(ink.accent.opacity(tint));
    let ground = color(surface).quantized();
    let wash14 = surface.blend(ink.accent.opacity(0.22));
    let foreground = on_ground(ink.foreground, ground, 7.1);
    Ink {
        surface,
        wash14,
        foreground: on_ground(foreground, color(wash14).quantized(), 4.9),
        muted: on_ground(ink.muted, ground, 5.6),
        accent: on_ground(ink.accent, ground, 3.6),
        ..*ink
    }
}

/// Tracks a list slot's vertical advance, setting the clip cut or fade height at the viewport foot.
pub(super) fn advance_slot(
    top: &mut f32,
    height: f32,
    scroll: f32,
    foot: f32,
    cut: &mut Option<f32>,
    fade: &mut f32,
) {
    if *top < foot && *top + height > foot {
        if foot - *top < height / 2. {
            *cut = Some(*top - scroll);
        } else {
            *fade = (foot - *top).min(COLUMN_FADE);
        }
    }
    *top += height;
}

pub(super) fn custom_ink(ink: &Ink, matched: bool) -> gpui::Hsla {
    let bg = if matched { ink.wash14 } else { ink.surface };
    on_ground(ink.accent, color(bg).quantized(), 4.9)
}

const LIVE_GAP: f32 = 14.;

pub(super) struct ResultRows {
    pub height: f32,
    caption: Option<f32>,
    share_chord_space: bool,
}

impl ResultRows {
    pub(super) fn stacked(&self) -> bool {
        self.caption.is_some()
    }
}

impl SheetView {
    pub(super) fn result_rows(&self, card_width: f32) -> ResultRows {
        let live = self.sheet.keyboard.is_some();
        let buttons = if self.sheet.editable() {
            self.edit_width + self.reset_width + super::controls::EDIT_GAP + LIVE_GAP
        } else {
            0.
        };
        let room = card_width - 2. * PAD - 2. - self.key_col - buttons - LIVE_GAP;
        let font = f32::from(self.typeface.caption);
        // Keep at least ten ems for a caption beside the shared chord and edit columns.
        let caption = (live && room < 10. * font).then_some(EDIT_ROW.max((1.4 * font).ceil()));
        let height = if live || self.sheet.is_palette() {
            EDIT_ROW + caption.unwrap_or(0.)
        } else {
            KEY_ROW
        };
        ResultRows {
            height,
            caption,
            share_chord_space: live && (card_width < SHEET_W || caption.is_some()),
        }
    }

    /// The ranked rows at the card's full width: the keyboard hit with its run bold, a dead row dimmed with its reason.
    pub(super) fn results(
        &self,
        measured: &Measured,
        layout: &ResultRows,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let catalog = &self.sheet.catalog;
        let query = &self.sheet.query;
        let keyboard = self.sheet.keyboard.is_some();
        let row_height = layout.height;
        let pad = if keyboard { ROW_PAD } else { PAD };
        let hover_on = crate::list::hover_wash::HoverWash::on(cx);
        let window_active = window.is_window_active();
        let search_focused = self.searching() && self.focus.is_focused(window);
        let show_keyboard_edge = window_active && !self.editing() && !search_focused;
        let edge = if self.results_focus.is_focused(window) && window_active {
            ink.controls.focus
        } else {
            ink.controls.rail_quiet
        };
        let focused = ink.focused_row();
        let [normal, preview, selected] = if keyboard {
            [0., 0.065, 0.15].map(|tint| result_ink(ink, tint))
        } else {
            [*ink, *ink, focused]
        };
        let mut fade = 0.;
        let mut cut = None;
        // Leave spacers for offscreen rows. Only mounted rows need shaped text and input listeners.
        let mut top = 0.;
        let scroll = self.sheet.scroll;
        let rows = self.sheet.ranked.iter().enumerate().map(|(index, row)| {
            let foot = scroll + measured.body;
            // Fade only the clipped slot, including when the cut falls inside a heading. Less than half of one reads as
            // a stray button edge, so the list ends on the slot before it instead.
            if self.sheet.result_head(index).is_some() {
                advance_slot(
                    &mut top,
                    result_heading(index),
                    scroll,
                    foot,
                    &mut cut,
                    &mut fade,
                );
            }
            advance_slot(&mut top, row_height, scroll, foot, &mut cut, &mut fade);
            if keyboard && (top < scroll || top > scroll + SHEET_H + row_height) {
                return div()
                    .id(("sheet-spacer", index))
                    .h(px(row_height))
                    .flex_none();
            }
            let lifted = match self.edit.target() {
                Some(action) => action == row.action,
                None => index == self.sheet.cursor && self.sheet.chosen(),
            };
            let over = !self.editing() && self.sheet.hover == Some(Hover::Result(index));
            let ink = if lifted {
                &selected
            } else if over {
                &preview
            } else {
                &normal
            };
            let label = row.label.resolve(catalog);
            let label_run = match_of(&label, query).map(|run| (run.start, run.length));
            let keys = self.sheet.result_keys(index);
            let key_run = if keyboard || label_run.is_none() {
                match_of(keys, query).map(|run| (run.start, run.length))
            } else {
                None
            };
            let place = row.where_.resolve(catalog);
            let reason = row.reason.resolve(catalog);
            let disabled = ink.controls.disabled_ink;
            let leaf = |color| if row.disabled { disabled } else { color };
            let ink = &Ink {
                foreground: leaf(ink.foreground),
                muted: leaf(ink.muted),
                ..*ink
            };
            let mut wording = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .whitespace_nowrap()
                .child(
                    washed(&label, label_run, lifted && !keyboard, ink.wash14, 0.)
                        .min_w_0()
                        .text_ellipsis(),
                );
            if !place.is_empty() {
                wording = wording.child(div().text_color(ink.muted).child(SharedString::from(
                    format!(" {}", catalog.tr_args("settings.sheet.in", &[&place])),
                )));
            }
            let raw_keys = keys;
            let keys = self
                .keys(&row.action, keys, key_run, lifted, ink)
                .when(layout.share_chord_space, |keys| {
                    keys.w_auto().max_w(px(self.key_col))
                });
            let wording = wording
                .text_color(ink.foreground)
                .debug_selector(move || format!("sheet-wording-{index}"));
            let line = div()
                .id(("sheet-result", index))
                .debug_selector({
                    let action = row.action.clone();
                    move || format!("sheet-action-{action}")
                })
                .h(px(row_height))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(if keyboard { LIVE_GAP } else { GAP }))
                .when(!keyboard, |line| line.mx(px(3.)).px(px(pad - 3.)))
                .when(keyboard, |line| line.px(px(pad)))
                .whitespace_nowrap()
                .text_color(ink.foreground);
            let line = if keyboard {
                crate::controls::focus_row(line, ink.controls, 0., lifted && show_keyboard_edge)
                    .when(lifted || over, |line| line.bg(ink.surface))
            } else {
                let line =
                    crate::controls::focus_row_edge(line, ink.controls, 0., lifted.then_some(edge));
                crate::controls::hover_row(line, ink.controls, lifted, hover_on)
            };
            let buttons = self.edit_buttons(
                index,
                &row.action,
                &label,
                raw_keys,
                ink,
                cx,
                lifted,
                layout.stacked(),
            );
            let line = if let Some(caption) = layout.caption {
                line.flex_col()
                    .items_stretch()
                    .gap_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_none()
                            .h(px(caption))
                            .child(wording),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .flex_none()
                            .h(px(EDIT_ROW))
                            .gap(px(LIVE_GAP))
                            .child(keys)
                            .children(buttons),
                    )
            } else {
                line.children(if keyboard {
                    [wording, keys]
                } else {
                    [keys, wording]
                })
                .children(buttons)
            };
            line.when(keyboard && !self.editing(), |line| {
                line.on_hover(cx.listener(move |view, over: &bool, _, cx| {
                    if *over {
                        view.sheet.hover = Some(Hover::Result(index));
                    } else if view.sheet.hover == Some(Hover::Result(index)) {
                        view.sheet.hover = None;
                    }
                    cx.notify();
                }))
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                if view.editing() {
                    return;
                }
                view.sheet.click(index);
                view.flush(cx);
            }))
            .when(row.disabled && !reason.is_empty(), |line| {
                line.child(
                    div()
                        .flex_none()
                        .text_color(ink.muted)
                        .child(SharedString::from(reason)),
                )
            })
        });
        let list = self.with_heads(rows, ink);
        self.body_to(cut, list, cx)
            .when(measured.most - scroll > 1. && fade > 0., |body| {
                body.child(Self::fade(0, measured.body, fade, ink))
            })
            .mx(px(-pad))
            .id("sheet-results")
            .when(!self.sheet.ranked.is_empty(), |body| {
                body.track_focus(&self.results_focus)
            })
    }
}
