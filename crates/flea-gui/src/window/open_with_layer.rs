use super::Shell;
use crate::g2::open_with_properties::shell::{Block, DialogShell, OpenWithShell};
use gpui::{div, prelude::*, AnyElement, Context, MouseButton, Window};

impl Shell {
    /// The card over one scrim on the window's highest layer; a press on the scrim cancels, a click on a button presses it as Enter does.
    pub(crate) fn open_with_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.sync_dialog_editor();
        let mut card = self.initial_open_with_card(cx)?;
        let open = self.open_with.as_ref()?;
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = crate::list::Palette::inherited(&window.text_style(), theme);
        self.rename.ime.palette = Some(crate::g2::file_ops::palette::CardPalette::from_list(
            &palette,
            self.corner,
        ));
        self.rename.ime.error_ink = false;
        if self.rename.ime.owner == Some(crate::g2::file_ops::dialog_editor::Slot::OpenWithSearch)
            && let Some(Block::Field(search)) = card.body.first_mut()
        {
            search.input = Some(cx.entity());
        }
        card.mask_keyboard_focus(window.is_window_active());
        self.load_open_with_icons(&card, window, cx);
        // Parts the card no longer draws, such as the list behind a no-match note, leave the record.
        open.frame.clear();
        let room = f32::from(window.viewport_size().width);
        let weak = cx.entity().downgrade();
        let wire = move |control, element: gpui::Stateful<gpui::Div>| {
            let weak = weak.clone();
            if control == crate::g2::open_with_properties::shell::Control::Applications {
                return element.on_scroll(move |event, _, cx| {
                    let _ = weak.update(cx, |shell, cx| {
                        let row = crate::g2::open_with_properties::shell::APP_ROW
                            * f32::from(shell.active_typeface().body)
                            / crate::g2::open_with_properties::shell::BOARD_BODY;
                        if let Some(open) = shell.open_with.as_mut() {
                            open.card.scroll(event, row);
                            cx.notify();
                        }
                    });
                    cx.stop_propagation();
                });
            }
            let hover = weak.clone();
            element
                .on_mouse_move(move |_, _, cx| {
                    if let crate::g2::open_with_properties::shell::Control::Application(at) =
                        control
                    {
                        let _ = hover.update(cx, |shell, cx| {
                            if crate::list::hover_wash::HoverWash::on(cx)
                                && shell
                                    .open_with
                                    .as_mut()
                                    .is_some_and(|open| open.card.hover(at))
                            {
                                cx.notify();
                            }
                        });
                        cx.stop_propagation();
                    }
                })
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |shell, cx| shell.activate_open_with(control, cx));
                    cx.stop_propagation();
                })
        };
        let drawn = OpenWithShell {
            wire: &wire,
            surface: theme.surface,
            measure: &open.frame,
        }
        .present(&card, &palette, &self.active_typeface(), self.corner, room);
        let scrim = cx.listener(|shell: &mut Shell, _: &gpui::MouseDownEvent, _, cx| {
            if let Some(open) = shell.open_with.as_mut() {
                let effects = open.card.press_at(0);
                shell.open_with_effects(effects, cx);
            }
        });
        Some(
            div()
                .id("op3-openwith-scrim")
                .debug_selector(|| "op3-openwith-scrim".into())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .bg(palette
                    .background
                    .opacity(flea::ui_logic_file_ops::card::scrim_alpha(0)))
                .on_mouse_down(MouseButton::Left, scrim)
                .child(drawn)
                .into_any_element(),
        )
    }
}
