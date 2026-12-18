//! Change Icon owns the captured path and the native text editor for its modal card.
use crate::{
    g2::{
        plugins::custom_icons,
        settings_pages::input::{self, Editor, Host, KeyUse},
    },
    state::Shell,
};
use flea::{custom_icons as disk, i18n::I18n};
use gpui::{
    deferred, div, prelude::*, App, Bounds, Context, Entity, FocusHandle, Pixels, ScrollHandle,
    WeakEntity, Window,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

#[cfg(test)]
mod a11y_layout_tests;
mod chrome;
mod keys;
mod settings;
#[cfg(test)]
pub(super) mod tests;
mod view;

pub(crate) fn layer(shell: &Entity<Shell>, cx: &App) -> Option<impl IntoElement + use<>> {
    let card = shell.read(cx).change_icon.clone()?;
    Some(
        deferred(div().absolute().top_0().left_0().size_full().child(card))
            .with_priority(usize::MAX),
    )
}

pub(crate) struct Card {
    shell: WeakEntity<Shell>,
    path: String,
    config: Result<std::path::PathBuf, String>,
    scrim_focus: FocusHandle,
    focus: keys::Focus,
    body_scroll: ScrollHandle,
    clip_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    focused_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pending_reveal: Rc<Cell<bool>>,
    #[cfg(test)]
    rendered_a11y: std::cell::RefCell<Option<(chrome::A11ySnap, chrome::A11ySnap)>>,
    editor: Editor,
    draft: String,
    directory: Option<bool>,
    phase: Phase,
    error: String,
    catalog: Arc<I18n>,
    typeface: crate::list::Typeface,
    corner: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Opening,
    Ready,
    Saving,
    Failed,
}

impl Shell {
    pub(crate) fn open_change_icon(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_icon_editor(path, disk::config(), window, cx);
    }

    fn open_icon_editor(
        &mut self,
        path: String,
        config: Result<std::path::PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !path.starts_with('/') {
            return;
        }
        self.dismiss_cards(cx);
        let shell = cx.entity().downgrade();
        let catalog = self.locale.catalog.clone();
        let typeface = self.active_typeface();
        let corner = self.corner;
        let card = cx.new(|cx| Card {
            shell,
            path: path.clone(),
            config: config.clone(),
            scrim_focus: cx.focus_handle(),
            focus: keys::Focus::new(cx),
            body_scroll: ScrollHandle::new(),
            clip_bounds: Rc::new(Cell::new(None)),
            focused_bounds: Rc::new(Cell::new(None)),
            pending_reveal: Rc::new(Cell::new(false)),
            #[cfg(test)]
            rendered_a11y: std::cell::RefCell::new(None),
            editor: Editor::default(),
            draft: String::new(),
            directory: None,
            phase: Phase::Opening,
            error: String::new(),
            catalog,
            typeface,
            corner,
        });
        let focus = card.read(cx).focus.input.clone();
        window.focus(&focus, cx);
        let existing = custom_icons::saved_value(&path, cx);
        let work = cx.background_executor().spawn(async move {
            let real = flea::bytename::view(&path);
            let writable = disk::can_edit_directory(&real);
            let saved = existing
                .or_else(|| {
                    config
                        .ok()
                        .and_then(|config| disk::load_overrides(&config).ok())
                        .and_then(|mut values| values.remove(&path))
                })
                .or_else(|| disk::folder_icon(&real));
            (writable, saved)
        });
        card.update(cx, |_, cx| {
            cx.spawn(async move |card, cx| {
                let (writable, saved) = work.await;
                let _ = card.update(cx, |card, cx| {
                    card.directory = writable.then_some(false);
                    card.draft = saved.unwrap_or_default();
                    card.phase = Phase::Ready;
                    card.sync_editor();
                    cx.notify();
                });
            })
            .detach();
        });
        self.change_icon = Some(card);
        cx.notify();
    }
}

impl Card {
    fn editable(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Failed)
    }

    fn request_reveal(&self) {
        self.pending_reveal.set(true);
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let id = cx.entity_id();
        let _ = self.shell.update(cx, |shell, cx| {
            if shell
                .change_icon
                .as_ref()
                .is_some_and(|card| card.entity_id() == id)
            {
                shell.change_icon = None;
                window.focus(&shell.overlay_return_focus(cx), cx);
                cx.notify();
            }
        });
    }

    fn save(&mut self, reset: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable() || (!reset && !disk::valid_value(&self.draft)) {
            return;
        }
        self.phase = Phase::Saving;
        let path = self.path.clone();
        let edited = path.clone();
        let value = (!reset).then(|| self.draft.clone());
        let config = self.config.clone();
        let directory = self.directory == Some(true);
        let work = cx.background_executor().spawn(async move {
            let file = config
                .as_ref()
                .ok()
                .map(|path| path.join("custom-icons.toml"));
            config
                .and_then(|config| disk::save(&config, &path, value.as_deref(), directory))
                .inspect_err(|error| {
                    if let Some(file) = file {
                        eprintln!("Change Icon for {path} in {}: {error}", file.display());
                    } else {
                        eprintln!("Change Icon for {path}: {error}");
                    }
                })
        });
        cx.spawn_in(window, async move |card, cx| {
            let result = work.await;
            let _ = cx.update(|window, cx| match result {
                Ok(overrides) => {
                    custom_icons::edited(&edited, overrides, cx);
                    let _ = card.update(cx, |card, cx| {
                        if !reset {
                            card.enable_custom_icons(window, cx);
                        }
                        card.close(window, cx);
                    });
                }
                Err(error) => {
                    let _ = card.update(cx, |card, cx| {
                        card.error = error;
                        card.phase = Phase::Failed;
                        card.sync_editor();
                        let retry = if disk::valid_value(&card.draft) {
                            keys::Stop::Apply
                        } else {
                            keys::Stop::Cancel
                        };
                        window.focus(card.focus.at(retry), cx);
                        card.request_reveal();
                        cx.notify();
                    });
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn enable_custom_icons(&self, window: &mut Window, cx: &mut Context<Self>) {
        use flea::{
            jsondoc::Json,
            ui_logic_settings_pages::{edit, pages},
        };
        let _ = self.shell.update(cx, |shell, cx| {
            if !pages::is_true(&shell.launch.settings.data, &["display", "customIcons"]) {
                shell.change_settings(
                    edit::setting("display.customIcons", Json::Bool(true)),
                    window,
                    cx,
                );
                custom_icons::sync(&shell.launch.settings.data, cx);
            }
        });
    }
}

impl Host for Card {
    fn editor(&self) -> &Editor {
        &self.editor
    }
    fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }
    fn draft(&self) -> Option<&str> {
        (self.editable()).then_some(self.draft.as_str())
    }
    fn input_focus(&self, _: &Window) -> &FocusHandle {
        &self.focus.input
    }
    fn input_catalog(&self) -> &Arc<I18n> {
        &self.catalog
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.publish() {
            self.draft = text;
            self.phase = Phase::Ready;
        }
        self.request_reveal();
        cx.notify();
    }
}

input::input_handler!(Card);
