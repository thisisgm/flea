use super::{
    config_watch::Watch,
    keymap::{Hints, Map},
    model::Model,
    wire::{flag, text, Wire},
};
use crate::jsondoc::Json;
use std::{
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

pub(super) struct Live {
    watch: Watch,
    paths: Vec<PathBuf>,
    previous: Json,
    locked_preset: bool,
    relist: bool,
    retry_locale: Option<Instant>,
}

impl Live {
    pub fn new(model: &Model, previous: Json, locked_preset: bool) -> Self {
        let paths = paths(model);
        let mut watch = Watch::default();
        watch.arm(&paths);
        Self {
            watch,
            paths,
            previous,
            locked_preset,
            relist: false,
            retry_locale: Some(Instant::now()),
        }
    }

    pub fn fd(&self) -> i32 {
        self.watch.fd()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.watch
            .deadline()
            .into_iter()
            .chain(self.retry_locale)
            .min()
    }

    pub fn prepare(&mut self, model: &mut Model, map: &Map, wire: &mut Wire) -> io::Result<()> {
        if self.watch.changed(&self.paths)
            || self.retry_locale.is_some_and(|at| Instant::now() >= at)
        {
            if model.refresh_frame_locale() {
                self.paths = paths(model);
                self.watch.arm(&self.paths);
                model.window(wire)?;
            }
            // A read that raced a save can decline the new catalog; sample again after the writer settles.
            self.retry_locale = (!model.i18n.sources_unchanged())
                .then(|| Instant::now() + Duration::from_millis(50));
            let settings = model.store.as_ref().map(|store| store.read_checked());
            if let Some((settings, false)) = settings {
                if settings != self.previous {
                    self.apply(model, map, &settings);
                    self.previous = settings;
                }
            }
        }
        if self.relist && model.pending.is_none() && model.prompts.trash.is_none() {
            self.relist = false;
            model.restore_path = model.current_path();
            model.refresh(wire)?;
        }
        Ok(())
    }

    fn apply(&mut self, model: &mut Model, map: &Map, settings: &Json) {
        let changed = |name| settings.get(name) != self.previous.get(name);
        let hidden = flag(settings, "hidden");
        if changed("hidden") && hidden != model.hidden {
            model.hidden = hidden;
            self.relist = true;
        }
        if changed("sort") {
            let sort = settings.get("sort").unwrap_or(&Json::Null);
            let name = text(sort, "key");
            let name = if name.is_empty() { "name" } else { name };
            let reverse = flag(sort, "reverse");
            if model.sort != name || model.reverse != reverse {
                model.sort = name.into();
                model.reverse = reverse;
                self.relist = true;
            }
        }
        let folders_first = settings
            .get("foldersFirst")
            .and_then(Json::as_bool)
            .unwrap_or(true);
        let group_by_kind = flag(settings, "groupByKind");
        if (changed("foldersFirst") && model.folders_first != folders_first)
            || (changed("groupByKind") && model.group_by_kind != group_by_kind)
        {
            model.folders_first = folders_first;
            model.group_by_kind = group_by_kind;
            self.relist = true;
        }
        if changed("wrapAtEnds") {
            model.wrap = flag(settings, "wrapAtEnds");
        }
        if changed("preview") {
            let preview = settings.get("preview").unwrap_or(&Json::Null);
            let previous = self.previous.get("preview").unwrap_or(&Json::Null);
            if preview.get("column") != previous.get("column") {
                model.preview_visible = preview
                    .get("column")
                    .and_then(Json::as_bool)
                    .unwrap_or(true);
                super::layout::release_preview_focus(model);
            }
            if preview.get("loadOn") != previous.get("loadOn") {
                model.preview_auto = text(preview, "loadOn") != "manual";
                model.preview_path.clear();
            }
        }
        if changed("menu") || changed("keyHints") {
            let view = super::render::menu_layout::View::new(settings);
            model.menu_view.hints = view.hints;
            model.menu_view.hidden = view.hidden;
        }
        model.completer.reload_places(settings);
        if !self.locked_preset && changed("keys") {
            model.preset = preset(settings).into();
            model.hints = Hints::new(map, &model.preset);
            if let Some(snapshot) = model.keycaps.take() {
                model.keycap_labels = Default::default();
                let _ = model.set_keycaps(snapshot, map);
            }
        }
    }
}

pub(super) fn preset(settings: &Json) -> &'static str {
    match text(settings, "keys") {
        "vim" => "vim",
        "mac" => "mac",
        "windows" => "windows",
        _ => "default",
    }
}

fn paths(model: &Model) -> Vec<PathBuf> {
    let mut paths = model
        .i18n
        .watched_paths()
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    if let Some(store) = &model.store {
        paths.extend(store.watched_paths().map(ToOwned::to_owned));
    }
    paths
}
