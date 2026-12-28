//! Selection recovery shares the strip's existing button and the menu's Restore command.
use super::board::{HOVER, PRESS};
use super::pane::TrashPane;
use crate::window::glass::producers::text_ink;
use flea::ui_logic_trash_browser::selection::Selection;
use gpui::{
    div, prelude::*, px, App, Context, Div, Hsla, MouseButton, SharedString, Stateful, TextRun,
    Window,
};

#[derive(Default)]
pub(super) struct Restore {
    pub visible: bool,
    pub focused: bool,
    hover: bool,
    pressed: Option<Selection>,
}

/// A toolbar action's look in one state: frame, wash, label ink and availability.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ButtonLook {
    pub frame: Hsla,
    pub wash: Option<Hsla>,
    pub label: Hsla,
    pub enabled: bool,
}

impl TrashPane {
    /// The Empty Trash label keeps the foreground role in every button state.
    pub(super) fn button_look(&self, window: &Window, cx: &App) -> ButtonLook {
        let ink = self.paint.borrow().ink;
        let available = self.empty_available();
        let focused = window.is_window_active() && self.empty_focused();
        let wash = match (available, self.button) {
            (true, b) if b.pressed && b.hover => Some(ink.foreground.opacity(PRESS)),
            (true, b) if b.hover && !b.pressed => Some(ink.foreground.opacity(HOVER)),
            _ => None,
        };
        ButtonLook {
            frame: if focused {
                ink.foreground
            } else {
                ink.muted_frame
            },
            wash,
            label: text_ink(
                if available {
                    ink.foreground
                } else {
                    ink.controls.disabled_ink
                },
                window,
                cx,
            ),
            enabled: available,
        }
    }

    /// Keep both labels whole. Narrow panes retain the selection menu (m).
    pub(super) fn fit_restore(&mut self, window: &Window) {
        let paint = self.paint.borrow();
        let b = paint.board;
        let width = |key| {
            let text = self.catalog.tr(key);
            let run = TextRun {
                len: text.len(),
                font: paint.font.clone(),
                color: paint.ink.foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .layout_line(&text, b.caption, &[run], None)
                    .width,
            )
            .ceil()
        };
        let fixed = 2. * b.pad_x + 3. * b.gap + 4. * (b.button_pad + 1.);
        self.restore.visible = fixed
            + width("trash.title")
            + width("trash.menu.restore")
            + width("trash.empty_action")
            <= self.width;
        drop(paint);
        if !self.restore.visible {
            self.restore.pressed = None;
            self.restore.hover = false;
        }
    }

    pub(super) fn restore_available(&self) -> bool {
        self.restore.visible
            && !self.host.view.busy()
            && !self.host.view.operation_active
            && !self.interaction_held()
            && !self.host.view.confirming
            && self.host.view.opened
            && self.host.view.selected_count() > 0
    }

    pub(super) fn on_restore(&self) -> bool {
        self.restore.focused && self.host.view.strip_focus && self.restore_available()
    }

    pub(super) fn focus_restore(&mut self, cx: &mut Context<Self>) {
        self.restore.focused = true;
        self.host.view.strip_focus = true;
        self.pump(cx);
    }

    pub(super) fn sync_restore(&mut self) {
        if self.restore.focused && !self.on_restore() {
            // Losing the selection must never transfer Return to Empty Trash.
            self.host.view.strip_focus = false;
            self.restore.focused = false;
        }
        if self.restore.pressed.is_some() && !self.restore_available() {
            self.restore.pressed = None;
        }
    }

    pub(super) fn restore_selection(&mut self, cx: &mut Context<Self>) {
        if self.restore_available() {
            self.host.view.arm.clear();
            self.host.view.strip_focus = false;
            self.host.action("restoreTrashSelection");
            self.pump(cx);
        }
    }

    pub(super) fn restore_button(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = self.paint.borrow().ink;
        let enabled = self.restore_available();
        let focused = window.is_window_active() && self.on_restore() && !self.keys_away;
        let look = ButtonLook {
            frame: if focused {
                ink.foreground
            } else {
                ink.muted_frame
            },
            label: text_ink(
                if enabled {
                    ink.foreground
                } else {
                    ink.controls.disabled_ink
                },
                window,
                cx,
            ),
            enabled,
            wash: (enabled && self.restore.hover).then(|| {
                ink.foreground.opacity(if self.restore.pressed.is_some() {
                    PRESS
                } else {
                    HOVER
                })
            }),
        };
        let label = self.catalog.tr("trash.menu.restore").into();
        self.strip_button("trash-restore", label, look, focused)
            .on_hover(cx.listener(|pane, hover: &bool, _, cx| {
                pane.restore.hover = *hover;
                cx.notify();
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|pane, _, _, cx| {
                    pane.restore.pressed = None;
                    cx.notify();
                }),
            )
            .when(enabled, |button| {
                button
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|pane, _, _, cx| {
                            pane.restore.pressed = Some(pane.host.view.selection.clone());
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(|pane, _, window, cx| {
                        let pressed = pane.restore.pressed.take();
                        if pressed.as_ref() == Some(&pane.host.view.selection)
                            && pane.restore_available()
                        {
                            window.focus(&pane.focus, cx);
                            pane.outside.focus();
                            pane.restore_selection(cx);
                        }
                        cx.notify();
                    }))
            })
    }

    pub(super) fn strip_button(
        &self,
        id: &'static str,
        label: SharedString,
        look: ButtonLook,
        focused: bool,
    ) -> Stateful<Div> {
        let ink = self.paint.borrow().ink;
        let board = self.board();
        #[cfg(test)]
        super::paint_tests::record_ink(id, look.label);
        let state = flea::ui_logic_file_ops::card::ButtonState {
            focused,
            disabled: !look.enabled,
            hovered: look.wash.is_some(),
            pressed: look.wash.is_some_and(|wash| wash.a == PRESS),
            ..Default::default()
        };
        let hit = px(crate::controls::HIT_MIN);
        // The smallest text sizes keep the strip as low as the folder's header, so its full height is the target.
        let tall = hit.min(px(board.strip_h - 1.));
        let plate = div()
            .id("trash-action-plate")
            .h(px(board.button_h))
            .min_w(hit)
            .px(px(board.button_pad) + px(1.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(board.caption)
            .child(label.clone());
        let plate =
            crate::controls::dialog_button(plate, ink.controls, f32::from(ink.radius), state);
        let button = div()
            .id(id)
            .debug_selector(move || id.into())
            .h(px(board.button_h).max(tall))
            .flex()
            .items_center()
            .flex_none()
            .child(plate);
        crate::accessibility::button(button, label, None, !state.disabled)
            .when(focused && !state.disabled, |button| {
                button.aria_active_descendant()
            })
    }
}
