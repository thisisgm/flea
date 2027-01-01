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

    pub(crate) fn hide_device(
        &mut self,
        side: usize,
        device: &flea::ui_logic_device_rail::RailEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .rail
            .as_ref()
            .and_then(|join| join.devices.read(cx).hide_key(device))
        else {
            return;
        };
        let normalized = flea::ui_logic_device_rail::hidden::normalize_hidden_id(&id);
        let current =
            flea::ui_logic_device_rail::hidden::hidden_devices(&self.launch.settings.data);
        if current.iter().any(|entry| entry.id == normalized) {
            return;
        }
        if current.len() >= flea::ui_logic_device_rail::hidden::MAX_HIDDEN_DEVICES {
            self.menu_notice(side, self.locale.catalog.tr("device.hide.limit"), cx);
            return;
        }
        let label = if device.label.trim().is_empty() {
            device.device.as_str()
        } else {
            device.label.as_str()
        };
        if let Some(patch) =
            flea::ui_logic_device_rail::hidden::hide_delta_patch(&normalized, label)
        {
            if let Some(join) = &self.rail {
                join.places.update(cx, |producer, _| {
                    producer.expect_hide_device(&device.device);
                });
            }
            self.change_settings(patch, window, cx);
        }
    }

    /// Retires acknowledged failed patches and surfaces a single limit notice if the locked merge dropped a Hide add.
    pub(super) fn finish_saved_write(
        &mut self,
        through: u64,
        document: &flea::jsondoc::Json,
        cx: &mut Context<Self>,
    ) {
        self.report_refused_hidden_device_adds(through, document, cx);
        let retried = self
            .settings
            .retried
            .iter()
            .find(|(id, _)| *id == through)
            .map_or(0, |(_, retried)| *retried);
        self.settings.failed.retain(|(id, _)| *id > retried);
        if let Some((_, written)) = self.settings.pending.iter().find(|(id, _)| *id == through) {
            for (id, patch) in &mut self.settings.failed {
                if *id < through {
                    super::store::unwritten(patch, written);
                }
            }
            self.settings
                .failed
                .retain(|(_, patch)| patch.as_object().is_some_and(|fields| !fields.is_empty()));
        }
    }

    /// Surfaces the localized 64-drive limit notice once when a concurrent locked merge dropped an add.
    fn report_refused_hidden_device_adds(
        &mut self,
        through: u64,
        document: &flea::jsondoc::Json,
        cx: &mut Context<Self>,
    ) {
        use flea::jsondoc::Json;
        use flea::ui_logic_device_rail::hidden::{
            hidden_devices, normalize_hidden_id, valid_hidden_id, MAX_HIDDEN_DEVICES,
        };
        let Some((_, written)) = self.settings.pending.iter().find(|(id, _)| *id == through) else {
            return;
        };
        let Some(entries) = written
            .get("places")
            .and_then(|places| places.get("hiddenDevices"))
            .and_then(Json::as_object)
            .filter(|entries| {
                entries
                    .iter()
                    .any(|(k, v)| v.as_str().is_some() && valid_hidden_id(k))
            })
        else {
            return;
        };
        let saved = hidden_devices(document);
        if saved.len() < MAX_HIDDEN_DEVICES {
            return;
        }
        let mut refused = Vec::new();
        for (raw_id, val) in entries {
            if val.as_str().is_none() || !valid_hidden_id(raw_id) {
                continue;
            }
            let norm = normalize_hidden_id(raw_id);
            let removed_later = self.settings.pending.iter().any(|(id, patch)| {
                *id > through
                    && patch
                        .get("places")
                        .and_then(|places| places.get("hiddenDevices"))
                        .and_then(Json::as_object)
                        .is_some_and(|map| {
                            map.iter().any(|(k, v)| {
                                matches!(v, Json::Null)
                                    && valid_hidden_id(k)
                                    && normalize_hidden_id(k) == norm
                            })
                        })
            });
            if !removed_later && !saved.iter().any(|entry| entry.id == norm) {
                refused.push(norm);
            }
        }
        if refused.is_empty() {
            return;
        }
        for (_, patch) in self
            .settings
            .pending
            .iter_mut()
            .chain(self.settings.failed.iter_mut())
        {
            if let Json::Obj(root) = patch
                && let Some((_, Json::Obj(places))) = root.iter_mut().find(|(k, _)| k == "places")
                && let Some((_, Json::Obj(map))) =
                    places.iter_mut().find(|(k, _)| k == "hiddenDevices")
            {
                map.retain(|(k, v)| {
                    !(v.as_str().is_some()
                        && valid_hidden_id(k)
                        && refused.iter().any(|id| id == &normalize_hidden_id(k)))
                });
            }
        }
        self.menu_notice(
            self.focus_side,
            self.locale.catalog.tr("device.hide.limit"),
            cx,
        );
    }

    #[cfg(test)]
    pub(crate) fn install_test_settings_worker(
        &mut self,
    ) -> std::sync::mpsc::Receiver<(u64, flea::jsondoc::Json, Option<flea::jsondoc::Json>)> {
        let (writes, rx) = std::sync::mpsc::channel();
        let (_tx, updates) = async_channel::unbounded();
        self.settings.worker = Some(super::store::Worker { writes, updates });
        rx
    }

    #[cfg(test)]
    pub(crate) fn apply_test_store_write(
        &mut self,
        store: &flea::uistore::Store,
        through: u64,
        patch: flea::jsondoc::Json,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut established = true;
        let update = super::store::write::write(
            Some(store),
            std::path::Path::new(""),
            store.file(),
            &mut established,
            through,
            patch,
            None,
        );
        self.receive_settings(update, window, cx);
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
