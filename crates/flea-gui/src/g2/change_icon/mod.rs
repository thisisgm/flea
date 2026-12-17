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
    deferred, div, prelude::*, App, Context, Entity, FocusHandle, KeyDownEvent, WeakEntity, Window,
};
use std::sync::Arc;

mod settings;
#[cfg(test)]
mod tests;
mod view;

pub(crate) fn layer(shell: &Entity<Shell>, cx: &App) -> Option<impl IntoElement> {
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
    focus: FocusHandle,
    editor: Editor,
    draft: String,
    directory: Option<bool>,
    phase: Phase,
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
            focus: cx.focus_handle(),
            editor: Editor::default(),
            draft: String::new(),
            directory: None,
            phase: Phase::Opening,
            catalog,
            typeface,
            corner,
        });
        let focus = card.read(cx).focus.clone();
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
                    card.directory = writable.then_some(true);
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
        let directory = self.directory.is_some_and(|checked| reset || checked);
        let work = cx.background_executor().spawn(async move {
            config.and_then(|config| disk::save(&config, &path, value.as_deref(), directory))
        });
        cx.spawn_in(window, async move |card, cx| {
            let result = work.await;
            let _ = cx.update(|window, cx| {
                if let Ok(overrides) = result {
                    custom_icons::edited(&edited, overrides, cx);
                    let _ = card.update(cx, |card, cx| card.close(window, cx));
                } else {
                    let _ = card.update(cx, |card, cx| {
                        card.phase = Phase::Failed;
                        card.sync_editor();
                        cx.notify();
                    });
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.text_menu_key(event, window, cx) {
            return;
        }
        if self.phase != Phase::Saving
            && event.keystroke.key == "escape"
            && self.editor.entry.marked.is_none()
        {
            self.close(window, cx);
        } else if self.editable() {
            match self.editor.key(event, cx) {
                KeyUse::Text => {
                    if !input::type_key(self, event, window, cx)
                        && event.keystroke.is_ime_in_progress()
                    {
                        return;
                    }
                }
                KeyUse::Handled => self.edited(cx),
                KeyUse::Command if event.keystroke.key == "enter" => self.save(false, window, cx),
                KeyUse::Command => {}
            }
        }
        cx.stop_propagation();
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
        &self.focus
    }
    fn input_catalog(&self) -> &Arc<I18n> {
        &self.catalog
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.publish() {
            self.draft = text;
            self.phase = Phase::Ready;
        }
        cx.notify();
    }
}

input::input_handler!(Card);
