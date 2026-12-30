//! The keyboard sheet reads the live rail and history, then hands each result to its original window owner.
use crate::{
    g2::settings_pages::{Request, Sheet, SheetView, Sources},
    state::Shell,
};
use flea::ui_logic_rail_places::rail::{Group, Kind};
use flea::ui_logic_settings_pages::{
    palette::Eligibility,
    sheet::{self, Decision, RailEntry},
};
use gpui::{App, AppContext, Context, Window};

impl Shell {
    fn sheet_sources_with(
        &self,
        menus: Vec<flea::ui_logic_settings_pages::sheet::MenuEntry>,
        cx: &App,
    ) -> Sources {
        let mut sources = Sources {
            home: std::env::var("HOME").unwrap_or_default(),
            menus,
            ..Sources::default()
        };
        if let Some(join) = &self.rail {
            let producer = join.places.read(cx);
            // A folded section still lends its places.
            sources.rail = producer
                .all_entries()
                .map(|entry| RailEntry {
                    label: crate::g2::rail_places::content::row_label(&self.locale.catalog, entry)
                        .to_string(),
                    group: match entry.group {
                        Group::Favourite | Group::Favorite => "favourite",
                        Group::Network => "network",
                        Group::Device => "device",
                        _ => "home",
                    }
                    .into(),
                    kind: if entry.kind == Kind::Recent {
                        "recent"
                    } else {
                        ""
                    }
                    .into(),
                    identity: format!("{:?}", entry.identity()),
                })
                .collect();
            sources.recent = producer
                .places
                .read(cx)
                .history
                .iter()
                .map(|visit| visit.path.clone())
                .collect();
        }
        sources
    }

    fn sheet_sources(&self, cx: &App) -> Sources {
        self.sheet_sources_with(self.sheet_menus(), cx)
    }

    fn palette_sources_and_eligibility(&self, cx: &App) -> (Sources, Eligibility) {
        use crate::navigation::history::Stack;
        let side = self.focus_side;
        let mut elig = Eligibility::default();
        elig.set(
            Eligibility::HAS_STOP_JOB,
            self.stop_job_target(cx).is_some(),
        );
        let trash_open =
            self.trash_opened(cx) && self.trash.as_ref().is_some_and(|h| h.side == side);
        elig.set(Eligibility::IN_TRASH, trash_open);
        elig.set(
            Eligibility::IN_DUAL,
            self.view == crate::window::startup::View::Dual,
        );
        elig.set(Eligibility::MULTI_TABS, self.strip.tabs[side].count() > 1);
        let menus = if trash_open {
            if let Some(trash) = self.trash.as_ref() {
                let view = trash.pane.read(cx).view();
                elig.set(Eligibility::HAS_ROWS, view.total > 0);
                elig.set(Eligibility::MULTI_SELECT, view.selected_count() > 1);
                elig.set(Eligibility::LIST_BUSY, view.busy() || view.operation_active);
            }
            Vec::new()
        } else {
            let menus = if self.palette_captured() {
                self.sheet_menu_snapshot(side, &self.menu.context, &self.menu_entries(), &mut elig)
            } else if let Some((side, background, context)) = self.sheet_menu_context() {
                // No capture stands while the listing loads; a choice then opens its own menu below.
                let rows = self.listing_menu_entries(side, background, context.clone(), Vec::new());
                self.sheet_menu_snapshot(side, &context, &rows, &mut elig)
            } else {
                Vec::new()
            };
            if let Some(host) = &self.panes[side] {
                elig.set(Eligibility::HAS_ROWS, host.pane.held.total > 0);
                elig.set(Eligibility::MULTI_SELECT, host.selected.len() > 1);
                if self.outlined(side) {
                    elig.set_creation_target(self.focused_creation_folder(side).map(|_| ()));
                }
                let searching = host.search.owner.active() || host.pane.state.search;
                elig.set(Eligibility::IN_SEARCH, searching);
                elig.set(
                    Eligibility::HAS_FILTER,
                    !searching && host.filter.owner.up(),
                );
                elig.set(
                    Eligibility::HAS_JUMP,
                    !searching && host.jump.owner.standing(),
                );
                elig.set(Eligibility::IN_RECENT, host.recent.on);
                elig.set(Eligibility::LIST_BUSY, host.pane.busy());
                elig.set(
                    Eligibility::CAN_BACK,
                    !host.nav.history.paths(Stack::Back).is_empty(),
                );
                elig.set(
                    Eligibility::CAN_FORWARD,
                    !host.nav.history.paths(Stack::Forward).is_empty(),
                );
                let preview_ctx = host
                    .preview
                    .as_ref()
                    .filter(|p| p.read(cx).visible)
                    .map(|p| p.read(cx).key_context());
                elig.set(
                    Eligibility::HAS_PREVIEW,
                    preview_ctx.is_some() || self.quick_look_open(cx),
                );
                elig.set(
                    Eligibility::HAS_PDF,
                    preview_ctx == Some(flea::keys::Context::Pdf),
                );
                elig.set(
                    Eligibility::HAS_MEDIA,
                    preview_ctx == Some(flea::keys::Context::Media),
                );
            }
            menus
        };
        (self.sheet_sources_with(menus, cx), elig)
    }

    pub(crate) fn refresh_sheet_sources(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.settings.sheet.clone() else {
            return;
        };
        if view.read(cx).sheet.is_palette() {
            let (sources, elig) = self.palette_sources_and_eligibility(cx);
            let unchanged = !elig.has(Eligibility::IN_TRASH) && {
                let sheet = &view.read(cx).sheet;
                sheet.eligibility == elig && sheet.sources == sources
            };
            if unchanged {
                return;
            }
            view.update(cx, |view, cx| {
                view.sheet.eligibility = elig;
                view.sheet.sources = sources;
                self.apply_trash_sheet(&mut view.sheet, cx);
                view.sheet.rerank();
                cx.notify();
            });
        } else {
            let sources = self.sheet_sources(cx);
            view.update(cx, |view, cx| view.set_sources(sources, cx));
        }
    }

    pub(crate) fn refresh_job_palette(&mut self, cx: &mut Context<Self>) {
        let changed = self.settings.sheet.as_ref().is_some_and(|view| {
            let sheet = &view.read(cx).sheet;
            sheet.is_palette()
                && sheet.eligibility.has(Eligibility::HAS_STOP_JOB)
                    != self.stop_job_target(cx).is_some()
        });
        if changed {
            self.refresh_sheet_sources(cx);
        }
    }

    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_modal(
            flea::ui_logic_settings_pages::palette::SheetMode::Palette,
            window,
            cx,
        );
    }

    pub(crate) fn open_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_modal(
            flea::ui_logic_settings_pages::palette::SheetMode::Shortcuts,
            window,
            cx,
        );
    }

    fn open_modal(
        &mut self,
        mode: flea::ui_logic_settings_pages::palette::SheetMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_pending_input();
        self.commit_jump_typing(self.focus_side, cx);
        self.resample_shortcuts(window, cx);
        self.user_keys.goto.cancel();
        self.settle_settings_close(cx);
        self.sync_settings(window, cx);
        self.settings.opened = false;
        self.settings.opened_from = self.keyboard.context;
        self.keyboard.disarm();
        if mode == flea::ui_logic_settings_pages::palette::SheetMode::Shortcuts {
            self.check_menu_zip(self.focus_side);
        } else if !self.wheel_blocked(cx) {
            self.begin_palette_menu(window, cx);
        }
        let preset = flea::ui_logic_settings_pages::pages::word(
            &self.launch.settings.data,
            &["keys"],
            "default",
        );
        let mut sheet = match mode {
            flea::ui_logic_settings_pages::palette::SheetMode::Palette => {
                let (sources, elig) = self.palette_sources_and_eligibility(cx);
                Sheet::new_palette_deferred(preset, self.locale.catalog.clone(), sources, elig)
            }
            flea::ui_logic_settings_pages::palette::SheetMode::Shortcuts => {
                Sheet::new(preset, self.locale.catalog.clone(), self.sheet_sources(cx))
            }
        };
        sheet.keycaps = crate::g2::context_menus::keycaps::watch(cx);
        sheet.bindings.seen = self.user_keys.seen.clone();
        sheet.bindings.facts = self.user_keys.facts.clone();
        #[cfg(test)]
        {
            sheet.bindings.sample_keys = self.user_keys.sample_keys;
        }
        if mode == flea::ui_logic_settings_pages::palette::SheetMode::Shortcuts {
            self.prepare_trash_sheet(&mut sheet, cx);
            sheet.set_keyboard(self.sheet_keyboard(preset, window.layout_mirrored(), cx));
        } else {
            self.apply_trash_sheet(&mut sheet, cx);
            sheet.requery();
        }
        self.mount_sheet(sheet, window, cx);
    }

    fn mount_sheet(&mut self, sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        let corner = self.corner;
        let typeface = self.settings_typeface(cx);
        let view = cx.new(|cx| {
            let mut view = SheetView::new(sheet, cx);
            view.corner = corner;
            view.typeface = typeface;
            window.focus(&view.focus, cx);
            view.forget_on_blur(window, cx);
            view
        });
        self.settings.sheet_subscription =
            Some(
                cx.subscribe_in(&view, window, |shell, _, request: &Request, window, cx| {
                    shell.settings_request(request.clone(), window, cx);
                }),
            );
        self.settings.sheet = Some(view);
        self.settings.sheet_sources_subscription = self.rail.as_ref().map(|join| {
            let producer = join.places.clone();
            let subscription = cx.observe_in(&producer, window, |shell, _, _, cx| {
                shell.refresh_sheet_sources(cx)
            });
            producer.update(cx, |producer, cx| {
                producer.load_places(cx);
                let path = flea::ui_logic_rail_places::recent::history_path(
                    &std::env::var("XDG_DATA_HOME").unwrap_or_default(),
                    &std::env::var("HOME").unwrap_or_default(),
                );
                producer
                    .places
                    .update(cx, |places, cx| places.reread_history(path, cx));
            });
            subscription
        });
        cx.notify();
    }

    pub(super) fn closing_sheet_decision(&self, cx: &gpui::App) -> Option<(Decision, bool)> {
        let sheet = &self.settings.sheet.as_ref()?.read(cx).sheet;
        let decision = sheet.decided.clone()?;
        let toggle_dual = sheet.is_palette()
            && matches!(&decision, Decision::Action { action } if action == "viewDual");
        Some((decision, toggle_dual))
    }

    pub(crate) fn settings_sheet_decision(
        &mut self,
        decision: Decision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match decision {
            Decision::Action { action } if action == "stopJob" => self.confirm_stop_job(window, cx),
            Decision::Action { action } => {
                if let Some(path) = flea::keys::user::goto_path(&action) {
                    self.goto_user_key(path.to_owned(), window, cx);
                } else if flea::keys::user::is_plugin_id(&action) {
                    self.run_action(
                        &action,
                        crate::window::external_action::Waiting::none(),
                        window,
                        cx,
                    );
                } else {
                    // Snapshot-backed Copy/Move To replies require listing focus; hand focus over before sending.
                    if matches!(action.as_str(), "copyToOther" | "moveToOther")
                        && (self.keyboard.context == flea::keys::Context::Rail
                            || self.dual_focus.rail.contains_focused(window, cx))
                    {
                        self.rail_focus(false, cx);
                        self.keyboard.context = flea::keys::Context::Listing;
                        window.focus(&self.focus, cx);
                    }
                    self.settings_host_action(&action, window, cx);
                }
            }
            Decision::Menu { menu_action, leaf } | Decision::Confirm { menu_action, leaf } => {
                let side = self.focus_side;
                if self.menu_launching(side)
                    || self.panes[side]
                        .as_ref()
                        .is_some_and(|host| host.pane.busy())
                {
                    let note = self.locale.catalog.tr("settings.sheet.loading");
                    self.status_note(&note, cx);
                    if self.menu.from_sheet {
                        self.retire_menu(window, cx);
                    }
                    return;
                }
                let empty = self.panes[side]
                    .as_ref()
                    .is_some_and(|host| host.pane.held.total == 0);
                if self.palette_captured() {
                    self.keyboard.context = flea::keys::Context::Listing;
                    window.focus(&self.focus, cx);
                } else if empty {
                    if !self.wheel_blocked(cx) {
                        let pane = self.geometry(window).rows(
                            side,
                            self.view == crate::window::startup::View::Dual,
                            self.slots.strip_height_for(side),
                        );
                        let centre = (pane.x + pane.width / 2., pane.y + pane.height / 2.);
                        self.open_menu(side, None, centre, window, cx);
                    }
                } else {
                    self.menu_keyboard_open(window, cx);
                }
                if self.menu.captured.is_some() {
                    self.menu.from_sheet = true;
                    self.menu.presentation.cancel();
                    self.menu.menu.borrow_mut().close();
                    self.menu.pending = Some((menu_action, leaf));
                    self.activate_menu(window, cx);
                }
            }
            decision @ Decision::Place { .. } => {
                let sources = self.sheet_sources(cx);
                if let Some(index) = sheet::place_index(&sources.rail, &decision) {
                    if let Some(join) = &self.rail {
                        join.places.update(cx, |producer, cx| {
                            producer.side = self.focus_side;
                            producer.activate_listed(index, cx);
                        });
                    }
                    self.route_rail(window, cx);
                }
            }
            Decision::Recent { path } => self.open_file(self.focus_side, path, window, cx),
            Decision::Disabled | Decision::Nothing => {}
        }
    }
}
