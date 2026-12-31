//! The unlock card's window owner: a locked rail row opens UnlockView over the panes, as ui/js/Unlock.js did in v0.3.12.
use crate::g2::device_rail::host::Effect;
use crate::g2::device_rail::seams::{DriveRow, RailView};
use crate::g2::device_rail::view::{HostEvent, UnlockView};
use crate::state::Shell;
use crate::window::navigate::Step;
use flea::ui_logic_rail_places::rail::Group;
use gpui::{prelude::*, AnyElement, App, Context, Entity, KeyDownEvent, Subscription, Window};

#[cfg(test)]
#[path = "unlock_tests.rs"]
mod tests;

/// The card, the pane whose locked row opened it, and the card's effect subscription.
pub(crate) struct Unlock {
    pub(crate) view: Entity<UnlockView>,
    side: usize,
    _events: Subscription,
}

impl Shell {
    /// A locked row's typed request opens the card over that row; the card is built on first use.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_unlock(
        &mut self,
        side: usize,
        device: &str,
        label: &str,
        size: u64,
        fstype: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.ensure_unlock(side, window, cx) else {
            return;
        };
        self.cancel_pending_input();
        view.update(cx, |view, cx| {
            view.open_for(device, label, size, fstype, window, cx)
        });
        cx.notify();
    }

    /// A launch before the rail's first listing uses the card's existing one-shot device namer.
    pub(crate) fn open_unlock_device(
        &mut self,
        device: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.ensure_unlock(self.focus_side, window, cx) else {
            return;
        };
        self.cancel_pending_input();
        view.update(cx, |view, cx| view.open_for_device(device, window, cx));
        cx.notify();
    }

    fn ensure_unlock(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<UnlockView>> {
        let rail = self.unlock_rail(cx);
        let join = self.rail.as_mut()?;
        if join.unlock.is_none() {
            let (catalog, runner) = (self.locale.catalog.clone(), join.device_runner.clone());
            let view = cx.new(|cx| UnlockView::new(catalog, runner, cx));
            let events =
                cx.subscribe_in(&view, window, |shell, _, event: &HostEvent, window, cx| {
                    shell.unlock_effect(&event.0, window, cx)
                });
            join.unlock = Some(Unlock {
                view,
                side,
                _events: events,
            });
        }
        let unlock = join.unlock.as_mut()?;
        unlock.side = side.min(1);
        let view = unlock.view.clone();
        view.update(cx, |view, _| view.rail = rail);
        Some(view)
    }

    /// The rail rebuilt: the card names a pending drive and lands the cursor on the unlocked row.
    pub(crate) fn unlock_rail_changed(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.unlock_view() else {
            return;
        };
        let rail = self.unlock_rail(cx);
        view.update(cx, |view, cx| view.rail_changed(rail, cx));
    }

    pub(crate) fn unlock_holds_keyboard(&self, cx: &App) -> bool {
        self.unlock_view()
            .is_some_and(|view| view.read(cx).host.opened())
    }

    /// Hands off any active unlock rollback before window close or app quit so LUKS containers are locked cleanly.
    pub(crate) fn unlock_shutdown(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<crate::g2::device_rail::view::RollbackDrain> {
        let unlock = self.rail.as_mut()?.unlock.take()?;
        unlock.view.update(cx, |view, cx| view.shutdown(cx))
    }

    /// Leave platform text to the focused card's IME handler.
    pub(crate) fn card_takes_text(&self, event: &KeyDownEvent, window: &Window, cx: &App) -> bool {
        use crate::g2::settings_pages::input::{is_platform_text_key, Host};

        is_platform_text_key(&event.keystroke)
            && (self
                .settings
                .sheet
                .as_ref()
                .is_some_and(|sheet| sheet.read(cx).takes_text(window))
                || (self.settings.opened
                    && (self
                        .settings
                        .panel
                        .as_ref()
                        .is_some_and(|panel| panel.read(cx).takes_text(window))
                        || self
                            .settings
                            .plugins
                            .pane
                            .as_ref()
                            .is_some_and(|pane| pane.read(cx).live_input(window))))
                || self
                    .unlock_view()
                    .is_some_and(|view| view.read(cx).takes_text(window))
                || self
                    .rail
                    .as_ref()
                    .and_then(|join| join.network.as_ref())
                    .is_some_and(|network| network.card.read(cx).takes_text(window)))
    }

    /// The card centred over the window under its own focus, above the panes and the rail.
    pub(crate) fn unlock_layer(&self, cx: &App) -> Option<AnyElement> {
        let view = self
            .unlock_view()
            .filter(|_| self.unlock_holds_keyboard(cx))?;
        Some(
            gpui::deferred(self.card_layer().child(view))
                .with_priority(2)
                .into_any_element(),
        )
    }

    fn unlock_view(&self) -> Option<Entity<UnlockView>> {
        self.rail
            .as_ref()
            .and_then(|join| join.unlock.as_ref())
            .map(|unlock| unlock.view.clone())
    }

    /// The rail as the unlock host reads it: every listed drive, and the drive rows drawn now.
    pub(super) fn unlock_rail(&self, cx: &App) -> Option<RailView> {
        let join = self.rail.as_ref()?;
        let producer = join.places.read(cx);
        let drawn = producer.sections.iter().flat_map(|section| &section.rows);
        let rows = drawn
            .enumerate()
            .filter(|(_, row)| row.group == Group::Device)
            .map(|(index, row)| DriveRow {
                index,
                device: row.device.clone(),
                path: row.path.clone(),
            })
            .collect();
        let heading = producer.model.borrow().heading_cursor.is_some();
        Some(RailView {
            devices: join.devices.read(cx).drawn_devices().cloned().collect(),
            rows,
            cursor: producer.cursor(),
            heading,
        })
    }

    fn unlock_effect(&mut self, effect: &Effect, window: &mut Window, cx: &mut Context<Self>) {
        let side = self
            .rail
            .as_ref()
            .and_then(|join| join.unlock.as_ref())
            .map_or(self.focus_side, |unlock| unlock.side);
        match effect {
            Effect::OpenInPane(path) | Effect::RailOpened(path) => {
                // OpenPlace never refuses: it supersedes a busy pane (no Busy) and reads no row (no NotLoaded).
                let _ = self.step(side, Step::OpenPlace(path.clone()), window, cx);
            }
            Effect::PollDevices => {
                if let Some(join) = &self.rail {
                    join.devices.update(cx, |source, cx| source.poll_now(cx));
                }
            }
            Effect::SetCursor(index) => {
                if let Some(join) = &self.rail {
                    join.places
                        .update(cx, |producer, cx| producer.set_cursor(*index, cx));
                }
            }
            Effect::Say(note, error) => {
                let text = crate::g2::device_rail::words::say(&self.locale.catalog, note);
                self.status_messages(cx, |messages, now| {
                    messages.say(
                        &text,
                        *error,
                        "",
                        flea::ui_logic_status_feedback::status::Hint::None,
                        now,
                    )
                });
            }
            Effect::FocusPane => {
                window.focus(&self.overlay_return_focus(cx), cx);
                self.keyboard.context = flea::keys::Context::Listing;
            }
            // The card's own children and name poll stay inside UnlockView.
            Effect::Card(_) | Effect::NameList(_) | Effect::NameKill | Effect::NameBound => {}
        }
        cx.notify();
    }
}
