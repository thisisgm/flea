//! Global custom tag display names: read from ui.json, write via settings, and open sidebar inline rename (#340).
use crate::state::Shell;
use flea::{
    ui_logic_context_menus::{
        build,
        places::{self, RailMenu},
        Entry,
    },
    ui_logic_device_rail::{mounts::rail_key, Kind as DeviceKind},
    ui_logic_rail_places::{
        rail::{Kind, RailEntry},
        tagnames::{self, CustomNames},
        tags,
    },
};
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn tag_names(&self) -> CustomNames {
        tagnames::custom_names(&self.launch.settings.data)
    }

    pub(crate) fn tag_place_menu(&self, entry: &RailEntry) -> Option<(String, Vec<Entry>)> {
        if entry.kind != Kind::Tag {
            return None;
        }
        let tag = entry.tag?;
        let custom = self.tag_names();
        let customized = tagnames::index_of_any(tag).is_some_and(|at| custom[at].is_some());
        places::tag_menu(tag, customized)
    }

    pub(crate) fn open_tag_rename(
        &mut self,
        side: usize,
        tag: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = self.rail.as_ref().is_some_and(|join| {
            join.places.update(cx, |producer, cx| {
                producer.start_captured_tag_rename(tag, cx)
            })
        });
        self.finish_rail_rename(started, side, window, cx);
    }

    pub(crate) fn finish_rail_rename(
        &mut self,
        started: bool,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if started {
            self.rail_focus(true, cx);
            window.focus(&self.dual_focus.rail, cx);
            self.keyboard.context = flea::keys::Context::Rail;
        } else {
            self.menu_notice(side, self.locale.catalog.tr("menu.refusal.unavailable"), cx);
        }
    }

    pub(crate) fn rename_tag(
        &mut self,
        side: usize,
        tag: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = tagnames::index_of_any(tag) else {
            self.menu_notice(side, self.locale.catalog.tr("menu.refusal.unavailable"), cx);
            return;
        };
        let clean = tagnames::sanitize_name(label);
        let default_label = self.locale.catalog.tr(tags::label_key(tags::NAMES[at]));
        let stored = if clean.is_empty() || clean == default_label {
            ""
        } else {
            &clean
        };
        if tagnames::name_conflicts(at, stored, &self.tag_names(), &self.locale.catalog) {
            self.menu_notice(
                side,
                self.locale.catalog.tr_args("jobs.rename.exists", &[&clean]),
                cx,
            );
            return;
        }
        let patch = tagnames::patch_slot(tagnames::SLOTS[at], stored);
        self.change_settings(patch, window, cx);
    }

    pub(crate) fn settle_settings_close(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.settings.panel.clone() {
            let notice = view.update(cx, |view, _| {
                if view.panel.editing_tag() {
                    view.close_session();
                }
                view.panel.take_tag_notice()
            });
            if let Some(notice) = notice {
                self.menu_notice(self.focus_side, notice, cx);
            }
        }
    }

    pub(super) fn settle_settings_request(
        &mut self,
        request: &crate::g2::settings_pages::Request,
        cx: &mut Context<Self>,
    ) {
        if *request == crate::g2::settings_pages::Request::Close {
            self.settle_settings_close(cx);
        }
    }
}

pub(crate) fn device_place_menu(
    entry: &RailEntry,
    device: &flea::ui_logic_device_rail::RailEntry,
) -> Option<(String, Vec<Entry>)> {
    let kind = match device.kind {
        DeviceKind::Volume => "volume",
        DeviceKind::Phone => "phone",
        _ => "disk",
    };
    let mount = build::RailEntry {
        group: "device".into(),
        kind: kind.into(),
        mounted: device.mounted,
        locked: device.locked,
        removable: device.removable,
        loop_device: device.origin.is_loop(),
        read_only: device.read_only,
        device: device.device.clone(),
        fixed: false,
    };
    match places::rail_menu_for(kind, &entry.path, None, "", 0, None, &mount) {
        RailMenu::Mount(rows) => Some((format!("device:{}", rail_key(device)), rows)),
        _ => None,
    }
}
