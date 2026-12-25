//! The chooser restores its view, follows the browser's persisted listing preferences and persists its view and thumbnail choices.
use super::Picker;
use crate::g2::context_menus::menu::Face;
use crate::grid::geometry::ThumbSize;
use crate::window::settings::store::{Update, Worker};
use flea::jsondoc::Json;
use gpui::Context;

pub(super) struct Preferences {
    pub(super) followed: Followed,
    pub(super) view_chosen: bool,
    relist: bool,
    writes: Option<std::sync::mpsc::Sender<(u64, Json, Option<Json>)>>,
    revision: u64,
    pending: Option<String>,
    pending_thumb: Option<(u64, ThumbSize)>,
    pending_modified_time: Option<(u64, bool)>,
    unsaved_thumb: Option<ThumbSize>,
}

/// What the browser's shared settings say, read again on every settings change.
pub(super) struct Followed {
    pub(super) hidden: bool,
    pub(super) ctrl_zoom: bool,
    // Settings > View "Open items with": "single" activates a row on one click, as the browser does (#372).
    pub(super) single_click: bool,
}

// The saved Show Hidden Files setting read before the window opens, so the first listing already carries it.
pub struct HiddenSeed(pub bool);

impl gpui::Global for HiddenSeed {}

impl HiddenSeed {
    pub fn read(data: &Json) -> Self {
        Self(data.get("hidden").and_then(Json::as_bool) == Some(true))
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            followed: Followed {
                hidden: false,
                ctrl_zoom: true,
                single_click: false,
            },
            view_chosen: false,
            relist: false,
            writes: None,
            revision: 0,
            pending: None,
            pending_thumb: None,
            pending_modified_time: None,
            unsaved_thumb: None,
        }
    }
}

// Settings > Display text size re-sizes an open chooser's face, as the window's own face follows it.
fn follow_text_size(data: &Json, cx: &mut gpui::App) {
    let Some(face) = cx
        .try_global::<crate::presentation::Fonts>()
        .map(|fonts| fonts.typeface(data))
    else {
        return;
    };
    if cx.try_global::<crate::list::Typeface>() != Some(&face) {
        cx.set_global(face);
        cx.refresh_windows();
    }
}

// The settings worker's compositor reading: Hyprland's animations switch and its corner radius.
pub(super) fn follow_compositor(reading: crate::compositor::Reading, cx: &mut gpui::App) {
    crate::motion::follow_hyprland(reading.animations, cx);
    crate::glyph_cut::follow_corner(reading.corner);
    cx.set_global(crate::compositor::Corner(reading.corner));
    cx.refresh_windows();
}

impl Picker {
    pub(crate) fn apply_settings(&mut self, data: &Json, cx: &mut Context<Self>) {
        crate::g2::plugins::custom_icons::sync(data, cx);
        crate::motion::follow_settings(data, cx);
        crate::glyph_cut::follow_settings(data);
        follow_text_size(data, cx);
        // The file chooser's empty folder and rows follow Settings > View, as the window's do.
        crate::g2::status_feedback::hero::EmptyLook::apply(data, cx);
        crate::list::hover_wash::HoverWash::apply(data, cx);
        self.jump_settings(data, cx);
        self.rail_favourites(data, cx);
        self.chrome.preset = data
            .get("keys")
            .and_then(Json::as_str)
            .unwrap_or("default")
            .to_owned();
        if let Some(filename) = &self.browse.filename {
            let vim = self.chrome.preset == "vim";
            filename.update(cx, |field, cx| {
                field.vim.follow(vim);
                cx.notify();
            });
        }
        self.preferences.followed.single_click =
            data.get("openMode").and_then(Json::as_str) == Some("single");
        let preview = data.get("preview");
        self.preferences.followed.ctrl_zoom = preview
            .and_then(|preview| preview.get("ctrlZoom"))
            .and_then(Json::as_bool)
            != Some(false);
        let size = self
            .preferences
            .pending_thumb
            .map(|(_, size)| size)
            .or(self.preferences.unsaved_thumb)
            .unwrap_or_else(|| {
                ThumbSize::named(
                    preview
                        .and_then(|preview| preview.get("thumbSize"))
                        .and_then(Json::as_str)
                        .unwrap_or("medium"),
                )
            });
        let hidden = self.show_hidden();
        self.preferences.followed.hidden = HiddenSeed::read(data).0;
        if !self.preferences.view_chosen && self.preferences.pending.is_none() {
            self.set_view(
                data.get("pickerView")
                    .and_then(Json::as_str)
                    .unwrap_or("list"),
                cx,
            );
        }
        let modified_time = self.preferences.pending_modified_time.map_or_else(
            || data.get("pickerModifiedTime").and_then(Json::as_bool) == Some(true),
            |(_, show)| show,
        );
        let (changed, modified_time_changed) = self.browse.listing.update(cx, |listing, cx| {
            let modified_time_changed = listing.set_modified_time(modified_time, cx);
            listing.set_thumbnail(size);
            (listing.apply_settings(data, cx), modified_time_changed)
        });
        if modified_time_changed && self.popup_menu.menu.borrow().face == Face::Header {
            self.popup_menu.close();
            cx.notify();
        }
        if changed || hidden != self.show_hidden() {
            self.preferences.relist = true;
        }
        self.relist_settings(cx);
        self.refill_grid(cx);
    }

    // The portal's flag or the window's own toggle outranks the browser's Show Hidden Files.
    pub(super) fn show_hidden(&self) -> bool {
        self.req.hidden.unwrap_or(self.preferences.followed.hidden)
    }

    // A submission in flight keeps its listing, so a settings re-list waits until it ends unanswered.
    pub(super) fn relist_settings(&mut self, cx: &mut Context<Self>) {
        if self.preferences.relist && !self.accept_state().submitting() && !self.answered() {
            self.preferences.relist = false;
            let path = self.listing.location.clone();
            self.open_folder(&path, cx);
        }
    }

    pub(super) fn follow_settings(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        if cx.has_global::<crate::state::constructor_fixture::NoSettingsWorker>() {
            return;
        }
        if let Ok(worker) = Worker::start() {
            self.watch_settings(worker, cx);
        }
    }

    pub(super) fn watch_settings(&mut self, worker: Worker, cx: &mut Context<Self>) {
        self.preferences.writes = Some(worker.writes.clone());
        let updates = worker.updates.clone();
        let reader = cx.spawn(async move |this, cx| {
            let _worker = worker;
            while let Ok(update) = updates.recv().await {
                if let Update::Compositor(reading) = update {
                    if this
                        .update(cx, |_, cx| follow_compositor(reading, cx))
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
                if let Update::Failed { through, .. } = &update {
                    let through = *through;
                    if this
                        .update(cx, |picker, cx| {
                            let preferences = &mut picker.preferences;
                            // A size the worker failed to save stays drawn for this chooser; the next wheel step writes again.
                            if let Some((revision, size)) = preferences.pending_thumb
                                && through >= revision
                            {
                                preferences.pending_thumb = None;
                                preferences.unsaved_thumb = Some(size);
                            }
                            if preferences
                                .pending_modified_time
                                .is_some_and(|(revision, _)| through >= revision)
                            {
                                preferences.pending_modified_time = None;
                            }
                            picker.say_key("settings.error.not_saved", true, cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
                let Update::Loaded {
                    document, through, ..
                } = update
                else {
                    continue;
                };
                if this
                    .update(cx, |picker, cx| {
                        if through >= picker.preferences.revision {
                            picker.preferences.pending = None;
                        }
                        if picker
                            .preferences
                            .pending_thumb
                            .is_some_and(|(revision, _)| through >= revision)
                        {
                            picker.preferences.pending_thumb = None;
                        }
                        if picker
                            .preferences
                            .pending_modified_time
                            .is_some_and(|(revision, _)| through >= revision)
                        {
                            picker.preferences.pending_modified_time = None;
                        }
                        picker.apply_settings(&document, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.keep(reader);
    }
    pub fn persist_picker_view(&mut self, mode: &str, cx: &mut Context<Self>) {
        if !matches!(mode, "list" | "grid") {
            return;
        }
        let Some(writes) = &self.preferences.writes else {
            return;
        };
        self.preferences.revision += 1;
        let patch = Json::Obj(vec![("pickerView".into(), Json::Str(mode.into()))]);
        if writes
            .send((self.preferences.revision, patch, None))
            .is_ok()
        {
            self.preferences.pending = Some(mode.into());
        } else {
            self.say_key("settings.error.not_saved", true, cx);
        }
    }

    pub(super) fn set_modified_time(&mut self, show: bool, cx: &mut Context<Self>) {
        let changed = self
            .browse
            .listing
            .update(cx, |listing, cx| listing.set_modified_time(show, cx));
        if !changed {
            return;
        }

        let Some(writes) = &self.preferences.writes else {
            return;
        };
        self.preferences.revision += 1;
        let revision = self.preferences.revision;
        let patch =
            flea::ui_logic_settings_pages::edit::setting("pickerModifiedTime", Json::Bool(show));
        if writes.send((revision, patch, None)).is_ok() {
            self.preferences.pending_modified_time = Some((revision, show));
        } else {
            self.say_key("settings.error.not_saved", true, cx);
        }
    }

    // A title tap's sort, written as the browser's folder and default sort.
    pub(super) fn persist_sort(&mut self, patch: Json, cx: &mut Context<Self>) {
        let Some(writes) = &self.preferences.writes else {
            return;
        };
        self.preferences.revision += 1;
        if writes
            .send((self.preferences.revision, patch, None))
            .is_err()
        {
            self.say_key("settings.error.not_saved", true, cx);
        }
    }

    pub(super) fn persist_thumbnail(&mut self, size: ThumbSize, cx: &mut Context<Self>) {
        let Some(writes) = &self.preferences.writes else {
            return;
        };
        self.preferences.revision += 1;
        let patch = Json::Obj(vec![(
            "preview".into(),
            Json::Obj(vec![("thumbSize".into(), Json::Str(size.name().into()))]),
        )]);
        if writes
            .send((self.preferences.revision, patch, None))
            .is_ok()
        {
            self.preferences.pending_thumb = Some((self.preferences.revision, size));
            self.preferences.unsaved_thumb = None;
        } else {
            self.say_key("settings.error.not_saved", true, cx);
        }
    }
}
