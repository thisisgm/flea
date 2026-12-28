//! The keys the open card or flash view holds, and the highest layer an open card draws on.
use super::*;

impl Shell {
    /// The open card or the flash view holds every key; Escape and the card's own keys answer, the rest stop here.
    pub(crate) fn archive_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.operations.archive.showing() {
            return false;
        }
        // A pane cover, not a modal: the rail or the other dual pane keeps its keys while it holds focus.
        if !self.operations.archive.card_open() {
            // A menu opened beside the flash is walked by the same keys, and Enter in it must not press Flash.
            if self.any_menu_active() || !self.flash_has_keys(window, cx) {
                return false;
            }
            if keys::key_of(event) == Some(keys::Key::Tab) && self.flash_to_rail(window, cx) {
                cx.stop_propagation();
                return true;
            }
        }
        if self.dialog_key(event, cx) {
            return true;
        }
        cx.stop_propagation();
        let Some(key) = keys::key_of(event).map(|key| key.read(window.layout_mirrored())) else {
            return true;
        };
        let catalog = self.locale.catalog.clone();
        let archive = &mut self.operations.archive;
        let target = archive.extract.target();
        let (side, effects) =
            if let Some(card) = archive.compress.as_mut().filter(|card| card.opened()) {
                (archive.card_side, card.key(&catalog, key))
            } else if archive.extract.opened() {
                (archive.card_side, archive.extract.key(&catalog, key))
            } else {
                (archive.flash_side, archive.flash.key(key))
            };
        self.clear_closed_extract(side, target, &effects);
        self.archive_effects(side, effects, window, cx);
        true
    }

    pub(crate) fn archive_key_events(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_key_up(cx.listener(|shell, event: &gpui::KeyUpEvent, _, cx| {
            if event.keystroke.key == "space" && shell.operations.archive.card_open() {
                shell.release_archive_eyes(cx);
            }
        }))
    }

    fn release_archive_eyes(&mut self, cx: &mut Context<Self>) {
        let archive = &mut self.operations.archive;
        let held = archive.compress.as_mut().filter(|card| card.eye_held());
        if !archive.extract.eye_held() && held.is_none() {
            return;
        }
        archive.extract.eye_release();
        if let Some(card) = held {
            card.eye_release(compress::Stop::Password);
            card.eye_release(compress::Stop::Confirm);
        }
        self.rename.ime.drawn.take();
        cx.notify();
    }

    /// The compress or extract card over its scrim, on the highest layer; the flash view is a pane cover and draws there.
    pub(crate) fn archive_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.operations.archive.card_open() {
            return None;
        }
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = crate::list::Palette::inherited(&window.text_style(), theme);
        let typeface = self.active_typeface();
        let catalog = self.locale.catalog.clone();
        let room = f32::from(window.viewport_size().width);
        let radius = self.corner;
        self.sync_dialog_editor();
        self.rename.ime.palette = Some(crate::g2::file_ops::palette::CardPalette::from_list(
            &palette, radius,
        ));
        self.rename.ime.error_ink = false;
        let archive = &mut self.operations.archive;
        archive.activation.get_or_insert_with(|| {
            cx.observe_window_activation(window, |shell, window, cx| {
                if !window.is_window_active() {
                    shell.release_archive_eyes(cx);
                }
            })
        });
        let mut card = match archive.compress.as_ref().filter(|card| card.opened()) {
            Some(card) => card.card(&catalog),
            None => archive.extract.card(&catalog),
        };
        let active = window.is_window_active();
        for block in &mut card.body {
            use super::super::cards::Block;
            match block {
                Block::Field(field) => {
                    if field.focused {
                        field.input = Some(cx.entity());
                    }
                    field.focused &= active;
                    field.eye_focused &= active;
                }
                Block::Chips(chips) => chips.focused &= active,
                Block::CheckLine(check) => check.focused &= active,
                _ => {}
            }
        }
        for button in &mut card.buttons {
            button.focused &= active;
        }
        let eyes = [archive.eye.clone(), archive.confirm_eye.clone()];
        let press = cx.listener(|shell: &mut Shell, hit: &Hit, window, cx| {
            let catalog = shell.locale.catalog.clone();
            let archive = &mut shell.operations.archive;
            let side = archive.card_side;
            let target = archive.extract.target();
            let effects = match archive.compress.as_mut().filter(|card| card.opened()) {
                Some(card) => card.click(&catalog, *hit),
                None => archive.extract.click(&catalog, *hit),
            };
            shell.clear_closed_extract(side, target, &effects);
            shell.archive_effects(side, effects, window, cx);
        });
        let drawn = StandIn.present_probed(
            &card,
            &palette,
            &typeface,
            room,
            radius,
            &eyes,
            Some(Rc::new(press)),
            crate::list::hover_wash::HoverWash::on(cx),
        );
        let ground = cx.listener(|shell: &mut Shell, _: &MouseDownEvent, window, cx| {
            let archive = &mut shell.operations.archive;
            let side = archive.card_side;
            let target = archive.extract.target();
            let effects = match archive.compress.as_mut().filter(|card| card.opened()) {
                Some(card) => card.press(&shell.locale.catalog.clone(), compress::Stop::Cancel),
                None => archive.extract.press(
                    &shell.locale.catalog.clone(),
                    super::super::extract::Stop::Cancel,
                ),
            };
            shell.clear_closed_extract(side, target, &effects);
            shell.archive_effects(side, effects, window, cx);
        });
        // DialogField's pressed state: a press held on a field's eye reveals that field alone until any release.
        let probes = eyes;
        // Capture runs before the card frame keeps the press, so the eye still sees a press the field answers too.
        let eye = cx.listener(move |shell: &mut Shell, event: &MouseDownEvent, _, cx| {
            if event.button != MouseButton::Left {
                return;
            }
            let archive = &mut shell.operations.archive;
            let on = |at: usize| {
                probes[at]
                    .get()
                    .is_some_and(|eye| eye.contains(&event.position))
            };
            match archive.compress.as_mut().filter(|card| card.opened()) {
                Some(card) if on(0) => card.eye_press(compress::Stop::Password),
                Some(card) if on(1) => card.eye_press(compress::Stop::Confirm),
                None if on(0) => archive.extract.eye_press(),
                _ => return,
            }
            cx.notify();
        });
        let release = || {
            cx.listener(|shell: &mut Shell, _: &MouseUpEvent, _, cx| {
                shell.release_archive_eyes(cx);
            })
        };
        Some(
            div()
                .id("op2-scrim")
                .debug_selector(|| "op2-scrim".into())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .bg(palette
                    .background
                    .opacity(flea::ui_logic_file_ops::card::scrim_alpha(0)))
                .on_mouse_down(MouseButton::Left, ground)
                .capture_any_mouse_up(release())
                // A release dragged off the window misses the scrim's hitbox, so it masks here.
                .on_mouse_up_out(MouseButton::Left, release())
                .child(div().size_full().capture_any_mouse_down(eye).child(drawn))
                .into_any_element(),
        )
    }
}
