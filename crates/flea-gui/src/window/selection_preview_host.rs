//! Production Shell mount, backend fanout and view visibility.
use super::*;
use crate::{backend::Event, state::Shell, window::startup::View};
use gpui::{AppContext, Window};

#[cfg(test)]
thread_local! {
    pub(crate) static PATH_COPIES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    pub(crate) static PRODUCER_PARSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(super) fn subject_directory(path: &str) -> String {
    #[cfg(test)]
    PATH_COPIES.set(PATH_COPIES.get() + 1);
    path.to_owned()
}

fn return_list_focus(
    view: &SelectionPreview,
    focus: &gpui::FocusHandle,
    keyboard: &mut flea::keys::Context,
    window: &mut Window,
    cx: &mut Context<SelectionPreview>,
) {
    if is_split_view(view.mode) && view.focus.contains_focused(window, cx) {
        window.focus(focus, cx);
        *keyboard = flea::keys::Context::Listing;
    }
}

fn show_list_empty(
    view: &mut SelectionPreview,
    focus: &gpui::FocusHandle,
    keyboard: &mut flea::keys::Context,
    window: &mut Window,
    cx: &mut Context<SelectionPreview>,
) {
    return_list_focus(view, focus, keyboard, window, cx);
    if view.refinement_mode != RefinementMode::Empty {
        view.clear_content(window, cx);
        view.refinement_mode = RefinementMode::Empty;
    }
}

pub(crate) fn settings(data: &Json) -> crate::columns::preview_host::PreviewSettings {
    let preview = data.get("preview").unwrap_or(&Json::Null);
    crate::columns::preview_host::PreviewSettings {
        column: preview.get("column").and_then(Json::as_bool) != Some(false),
        automatic: preview.get("loadOn").and_then(Json::as_str) != Some("manual"),
        manual_hold: false,
    }
}
pub(crate) fn share(data: &Json) -> f32 {
    data.get("preview")
        .and_then(|v| v.get("width"))
        .and_then(Json::as_f64)
        .unwrap_or(0.) as f32
}

/// preview.tracks: each Columns track's weight left of the third, empty for equal tracks.
pub(crate) fn tracks(data: &Json) -> Vec<f32> {
    data.get("preview")
        .and_then(|v| v.get("tracks"))
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Json::as_f64)
                .map(|w| w as f32)
                .collect()
        })
        .unwrap_or_default()
}

impl Shell {
    /// The retained renderer shared with the pane and future expanded-preview host.
    pub fn selection_preview(&self, side: usize) -> Option<Entity<SelectionPreview>> {
        self.panes.get(side)?.as_ref()?.preview.clone()
    }

    pub(crate) fn sync_selection_previews(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let geometry = self.geometry(window);
        let covered = self.quick_look_open(cx);
        let setting = settings(&self.launch.settings.data);
        let preview = self
            .launch
            .settings
            .data
            .get("preview")
            .unwrap_or(&Json::Null);
        for side in 0..2 {
            let Some(host) = self.panes[side].as_mut() else {
                continue;
            };
            let visible = side == 0
                && match self.view {
                    View::Columns => setting.column,
                    View::List | View::Grid => geometry.list_preview.is_some(),
                    View::Dual => false,
                }
                && self.slots.covers[side].is_none()
                && !host.stopped
                && host.backend.is_some();
            if host.preview.is_none() && visible {
                let entity = cx.new(|cx| {
                    SelectionPreview::new(
                        host.preview_port.clone(),
                        self.locale.catalog.clone(),
                        host.list.borrow().typeface.clone(),
                        cx,
                    )
                });
                host.preview_watch = Some(cx.observe(&entity, |_, _, cx| cx.notify()));
                host.preview = Some(entity);
            }
            let Some(entity) = host.preview.clone() else {
                continue;
            };
            if let Some(columns) = host.columns.as_mut() {
                columns.preview_hosted = visible;
            }
            let current = entity.read(cx);
            if !visible && !current.visible && current.outbox.borrow().is_empty() {
                continue;
            }
            let mode = self.view;
            let focus = &self.focus;
            let keyboard = &mut self.keyboard.context;
            entity.update(cx, |view, cx| {
                if !visible {
                    if view.visible {
                        return_list_focus(view, focus, keyboard, window, cx);
                        view.hide(window, cx);
                    }
                    return;
                }
                if view.mode != mode && view.visible {
                    return_list_focus(view, focus, keyboard, window, cx);
                    view.hide(window, cx);
                }
                if covered {
                    view.pause(window, cx);
                    return;
                }
                let (width, height) = geometry.list_preview.map_or_else(
                    || column_size(host, &geometry, &self.slots, &self.launch.settings),
                    |rect| (rect.width, rect.height),
                );
                view.mode = mode;
                view.width = width;
                view.height = height;
                view.face = host.list.borrow().typeface.clone();
                view.catalog = self.locale.catalog.clone();
                view.corner = self.corner;
                view.automatic = setting.automatic;
                view.full_facts = self
                    .launch
                    .settings
                    .data
                    .get("previewFacts")
                    .and_then(Json::as_str)
                    == Some("full");
                let busy = host.pane.busy();
                let retains_rows = host.pane.swap.retains_rows();
                let settling = host.input.cursor_settle.waiting(&host.pane);
                let split = is_split_view(mode);
                view.list_drag_width = self
                    .list_preview
                    .drag
                    .filter(|drag| split && drag.live_width.is_some())
                    .map(|drag| drag.start_width);
                if split {
                    if !view.visible {
                        view.observe_frames(window, cx);
                        view.visible = true;
                    }
                    let commits = host.pane.swap.counters.commits;
                    if view
                        .navigation_commit
                        .is_some_and(|before| before != commits)
                    {
                        return_list_focus(view, focus, keyboard, window, cx);
                        view.clear_content(window, cx);
                        view.navigation_commit = None;
                    } else if !busy {
                        view.navigation_commit = None;
                    }
                    let shown = host.filter.shown_total(host.pane.held.total);
                    if shown == 0 && (host.filter.shown.is_some() || !busy) {
                        show_list_empty(view, focus, keyboard, window, cx);
                        return;
                    }
                    if busy && !retains_rows {
                        view.hold_navigation(commits, window, cx);
                        if host.pane.held.rows.is_empty() && view.drawn.is_some() {
                            return_list_focus(view, focus, keyboard, window, cx);
                            view.clear_content(window, cx);
                        }
                        return;
                    }
                    if host.pane.held.row(host.pane.cursor).is_none() {
                        view.refinement_mode = RefinementMode::Deferred;
                        view.hold_follow(None, window, cx);
                        return;
                    }
                }
                let subject = Subject::for_pane(host, mode);
                if split && subject.is_none() && !settling && !busy {
                    show_list_empty(view, focus, keyboard, window, cx);
                    return;
                }
                let folder_wait = !split
                    && view.drawn.is_some()
                    && host.columns.as_ref().is_some_and(|columns| {
                        columns.area.host.preview_visible(columns.area.settings)
                    });
                if !split && !view.visible && (busy || settling || subject.is_some() || folder_wait)
                {
                    view.observe_frames(window, cx);
                    view.visible = true;
                }
                view.refinement_mode =
                    if settling || view.list_drag_width.is_some() || (split && busy) {
                        RefinementMode::Deferred
                    } else {
                        RefinementMode::Active
                    };
                if settling || (busy && retains_rows) {
                    view.hold_follow(subject.as_ref(), window, cx);
                    return;
                }
                if busy {
                    view.follow(None, false, false, window, cx);
                    return;
                }
                if split
                    && subject
                        .as_ref()
                        .is_some_and(|subject| subject.row.dir && subject.selected_count <= 1)
                {
                    view.follow_folder(subject, window, cx);
                    return;
                }
                if subject.is_none() && !folder_wait {
                    if view.visible {
                        view.hide(window, cx);
                    }
                    return;
                }
                let path = host.pane.path();
                if view
                    .class
                    .as_ref()
                    .is_none_or(|(directory, _)| directory != path)
                {
                    view.class = Some((path.to_owned(), "?".into()));
                    view.outbox.borrow_mut().push(r#"{"c":"fsinfo"}"#.into());
                }
                let class = view.class.as_ref().map_or("?", |(_, class)| class.as_str());
                if class == "?" && setting.automatic {
                    return;
                }
                let class_on = match class {
                    "network" => preview.get("thumbNetwork").and_then(Json::as_bool) == Some(true),
                    "phone" => preview.get("thumbPhone").and_then(Json::as_bool) == Some(true),
                    "usb" => preview.get("thumbUsb").and_then(Json::as_bool) != Some(false),
                    _ => true,
                };
                let manual = !setting.automatic
                    || (!class_on
                        && preview.get("thumbnails").and_then(Json::as_str) != Some("off"));
                view.follow(subject, manual, false, window, cx);
            });
            let view = entity.read(cx);
            if !view.visible && view.outbox.borrow().is_empty() {
                continue;
            }
            view.port.0.borrow_mut().wanted = false;
            for line in std::mem::take(&mut *entity.read(cx).outbox.borrow_mut()) {
                if let Some(backend) = host.backend.as_ref().filter(|_| !host.stopped) {
                    if let Err(error) = backend.line(line) {
                        host.stopped = true;
                        host.record_error(error, &self.locale);
                        break;
                    }
                }
            }
        }
    }

    pub(crate) fn hold_list_preview_navigation(
        &self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_split_view(self.view) {
            return;
        }
        let Some(host) = self.panes[side]
            .as_ref()
            .filter(|host| host.pane.busy() && !host.pane.swap.retains_rows())
        else {
            return;
        };
        if let Some(view) = host.preview.as_ref().filter(|view| {
            let view = view.read(cx);
            view.visible && is_split_view(view.mode)
        }) {
            let commits = host.pane.swap.counters.commits;
            view.update(cx, |view, cx| view.hold_navigation(commits, window, cx));
        }
    }

    pub(crate) fn selection_preview_event(
        &mut self,
        side: usize,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entity) = self.panes[side]
            .as_ref()
            .and_then(|host| host.preview.as_ref())
            .filter(|entity| entity.read(cx).visible)
            .cloned()
        else {
            return false;
        };
        match event {
            Event::Failed(_) | Event::Drained => entity.update(cx, |view, cx| {
                return_list_focus(view, &self.focus, &mut self.keyboard.context, window, cx);
                view.hide(window, cx);
            }),
            Event::FilesystemDetails { facts, class } => entity.update(cx, |view, cx| {
                if view
                    .class
                    .as_ref()
                    .is_some_and(|(path, _)| path == &facts.path)
                {
                    view.class = Some((facts.path.clone(), class.clone()));
                    cx.notify();
                }
            }),
            Event::ListDetails(crate::list::sizes::Reply::Filesystem { path, class }) => entity
                .update(cx, |view, cx| {
                    if view
                        .class
                        .as_ref()
                        .is_some_and(|(directory, _)| directory == path)
                    {
                        view.class = Some((path.clone(), class.clone()));
                        cx.notify();
                    }
                }),
            Event::Producer(line) => {
                #[cfg(test)]
                PRODUCER_PARSES.set(PRODUCER_PARSES.get() + 1);
                let Ok(document) = flea::jsondoc::parse(line) else {
                    return false;
                };
                return entity.update(cx, |view, cx| view.on_line(&document, line, window, cx));
            }
            _ => {}
        }
        false
    }

    pub(crate) fn stop_selection_previews(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for host in self.panes.iter().flatten() {
            if let Some(preview) = &host.preview {
                preview.update(cx, |preview, cx| preview.hide(window, cx));
            }
        }
    }
}

fn column_size(
    host: &crate::window::pane::PaneHost,
    geometry: &crate::window::composition::Geometry,
    slots: &crate::window::composition::Slots,
    settings: &crate::window::startup::Settings,
) -> (f32, f32) {
    let width = crate::columns::geometry::Layout::weighted(
        geometry.panes[0].width,
        Some(settings.columns as f64),
        share(&settings.data).into(),
        None,
        &tracks(&settings.data),
    )
    .third_width;
    let search = if host.search.owner.active() {
        crate::list::Metrics::for_typeface(&host.list.borrow().typeface).header
    } else {
        0.
    };
    let height = geometry.content_height(View::Columns, slots.strip_height_for(0) + search);
    (width, height)
}
