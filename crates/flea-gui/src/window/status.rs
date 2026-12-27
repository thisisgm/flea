//! The window's footer joins the pane count and disk facts around fb1's message service.
use crate::{
    g2::status_feedback::{
        line::{MessageLine, NoticeEnded},
        observe::Paint,
    },
    list::{Metrics, Palette, Typeface},
    pane::states::Kind,
    state::Shell,
};
use flea::{
    i18n::I18n,
    ui_logic_status_feedback::{status::Hint, undo_again},
};
use gpui::{div, prelude::*, px, AppContext, Context, Entity, Render, SharedString, Window};
use std::sync::Arc;
#[path = "status_counts.rs"]
mod counts;
#[path = "status_detail.rs"]
mod detail;
pub(super) use detail::DetailLayout;
#[path = "status_filesystem.rs"]
mod filesystem;
#[path = "status_footer.rs"]
mod handoff;
#[path = "status_measure.rs"]
mod measure;
#[path = "status_render.rs"]
mod render;
pub(crate) use filesystem::Filesystem;
#[cfg(test)]
#[path = "status_paint_tests.rs"]
pub(crate) mod paint_tests;

pub(crate) struct Footer {
    pub line: Entity<MessageLine>,
    pub(super) external_line: Option<Entity<MessageLine>>,
    pub painted: Paint,
    pub path: String,
    pub total: usize,
    pub selected: usize,
    pub kind: Kind,
    pub counts: SharedString,
    compact_counts: Option<SharedString>,
    pub filesystem: SharedString,
    disk_capacity: Option<SharedString>,
    /// The left zone's text as last laid out, cut with an ellipsis when it outgrows its zone.
    pub counts_text: gpui::TextLayout,
    lines: measure::Lines,
    folder_counts: counts::FolderCache,
    // The search receipt last handed to the message line, so a frame at rest says nothing new.
    search: String,
    search_running: bool,
    pane_line: Option<handoff::PaneLine>,
    pub border_width: gpui::Pixels,
    pub width: f32,
    pub zone_width: f32,
    probe: Option<crate::visual::Probe>,
    revision: u64,
    _changed: gpui::Subscription,
}

impl Footer {
    pub(crate) fn message_line(&self) -> Entity<MessageLine> {
        self.external_line.as_ref().unwrap_or(&self.line).clone()
    }
    fn new(preset: &str, catalog: Arc<I18n>, cx: &mut Context<Self>) -> Self {
        let line = cx.new(|cx| MessageLine::new(preset, catalog, cx));
        let changed = cx.observe(&line, |_, _, cx| cx.notify());
        Self {
            line,
            external_line: None,
            painted: Default::default(),
            path: String::new(),
            total: 0,
            selected: 0,
            kind: Kind::Loading,
            counts: SharedString::default(),
            compact_counts: None,
            filesystem: SharedString::default(),
            disk_capacity: None,
            counts_text: Default::default(),
            lines: Default::default(),
            folder_counts: Default::default(),
            search: String::new(),
            search_running: false,
            pane_line: None,
            border_width: px(0.),
            width: 0.,
            zone_width: 0.,
            probe: None,
            revision: 0,
            _changed: changed,
        }
    }
}

impl Shell {
    pub(crate) fn footer(&mut self, cx: &mut Context<Self>) -> Entity<Footer> {
        let preset = self
            .launch
            .settings
            .data
            .get("keys")
            .and_then(flea::jsondoc::Json::as_str)
            .unwrap_or("default");
        let catalog = self.locale.catalog.clone();
        let footer = self.surfaces[0]
            .footer
            .get_or_insert_with(|| cx.new(|cx| Footer::new(preset, catalog, cx)))
            .clone();
        if self.surfaces[0].footer_watch.is_none() {
            let line = self.footer_undo_line(&footer, cx);
            self.surfaces[0].footer_watch = Some(cx.observe(&line, |shell, line, cx| {
                let detail = line.read_with(cx, |line, _| line.drawn().detail.clone());
                if shell.surfaces[0].detail_text != detail {
                    shell.surfaces[0].detail_text = detail;
                    cx.notify();
                }
            }));
            // The notice channel's own clock ends the operation line that a listing keeps.
            let ended = cx.subscribe(&line, |shell, _, _: &NoticeEnded, cx| {
                for host in shell.panes.iter_mut().flatten() {
                    host.end_operation_line();
                }
                cx.notify();
            });
            self.surfaces[0].notice_watch = Some(ended);
        }
        footer
    }

    pub(crate) fn status_refused(
        &mut self,
        operation: &str,
        message: &str,
        named: &str,
        cx: &mut Context<Self>,
    ) {
        self.status_refused_with_undo(operation, message, named, Default::default(), cx);
    }

    pub(super) fn status_refused_with_undo(
        &mut self,
        operation: &str,
        message: &str,
        named: &str,
        undo: flea::protocol::UndoProgress,
        cx: &mut Context<Self>,
    ) {
        let catalog = &self.locale.catalog;
        let cause = flea::ui_logic_status_feedback::errors::sentence(operation, message, named)
            .render(catalog);
        let sentence = undo_again::append(cause, undo, catalog);
        self.status_messages(cx, |messages, now| {
            messages.say(&sentence, operation != "sort", "", Hint::None, now)
        });
    }

    /// Says a translated sentence in the footer as a note, for input the pane holds or cannot act on.
    pub(crate) fn status_note(&mut self, text: &str, cx: &mut Context<Self>) {
        handoff::note(self, text, cx);
    }

    pub(crate) fn sync_footer(&mut self, width: f32, cx: &mut Context<Self>) {
        let footer = self.footer(cx);
        let Some(host) = &self.panes[self.focus_side] else {
            return;
        };
        let trash = counts::trash(self, cx);
        let in_trash = trash.is_some();
        let flash = trash.is_none().then(|| counts::flash(self)).flatten();
        let in_flash = flash.is_some();
        let trash = trash.or(flash);
        let counts::Snapshot {
            kind,
            total,
            selected,
            text: counts,
            compact: compact_counts,
        } = trash.unwrap_or_else(|| footer.read(cx).folder_counts.folder(host, self));
        let catalog = &self.locale.catalog;
        let fs = &mut self.surfaces[self.focus_side].filesystem;
        fs.enter(&host.path);
        // RecentMode.js: Recent spans disks and asks for no figures, so its bar answers unknown.
        let recent = host.recent.on;
        if !recent
            && !host.pane.busy()
            && fs.listing != Some(host.pane.held.listing)
            && !host.stopped
        {
            fs.listing = Some(host.pane.held.listing);
            if !fs.requested(&host.pane)
                && let Some(backend) = &host.backend
            {
                let _ = backend.fsinfo();
            }
        }
        let filesystem = fs.label(recent, kind, &self.locale);
        // HIG search.png: the landed receipt stands before the disk facts while search lives.
        let (path, state_message, retry, search, search_running) = if in_trash || in_flash {
            (
                catalog.tr(if in_trash {
                    "trash.title"
                } else {
                    "archive.flash.title"
                }),
                String::new(),
                String::new(),
                String::new(),
                false,
            )
        } else {
            // StatusBar.qml keyHint compares against the sentence the state slot draws, a refusal's own when there is one.
            let drawn = matches!(
                host.pane.state.kind,
                crate::pane::states::Kind::Error | crate::pane::states::Kind::Locked
            )
            .then(|| self.surfaces[self.focus_side].refused(catalog))
            .flatten();
            (
                host.path.clone(),
                drawn.map_or_else(
                    || host.state_text.message.clone(),
                    |facts| facts.sentence.to_string(),
                ),
                host.retry_text(),
                crate::g2::file_search::Search::status(&host.search.owner, catalog).0,
                host.search.owner.session.live() && host.search.owner.session.running,
            )
        };
        let scan_errors = self
            .surfaces
            .each_ref()
            .map(|surface| surface.displayed_scan_error());
        let revision = self.locale.revision;
        let catalog = self.locale.catalog.clone();
        let probe = self
            .visual
            .pending
            .as_ref()
            .map(|_| self.visual.probe.clone());
        let changed = handoff::sync(
            &footer,
            handoff::Snapshot {
                path,
                kind,
                total,
                selected,
                counts,
                compact_counts,
                filesystem,
                width,
                revision,
                catalog,
                probe,
                search,
                search_running,
                line: handoff::PaneLine {
                    state_message,
                    retry,
                    scan_errors,
                },
            },
            cx,
        );
        if changed {
            self.refresh_shared_slots();
        }
        self.slots.status = Some(footer.into());
    }

    pub(crate) fn status_escape(&mut self, cx: &mut Context<Self>) -> bool {
        // Focus.js:187-190: a standing filter or search takes Escape before the status line acknowledges an error; a pinned filter never takes it.
        if self.panes[self.focus_side].as_ref().is_some_and(|host| {
            host.jump.owner.up()
                || (host.filter.owner.up() && !host.filter.owner.pinned())
                || host.pane.state.search
                || host.pane.swap.session.open()
                || !host.pane.state.query.is_empty()
        }) {
            return false;
        }
        let Some(footer) = &self.surfaces[0].footer else {
            return false;
        };
        let line = footer.read_with(cx, |footer, _| footer.line.clone());
        let error = line.read_with(cx, |line, _| line.messages().shown().is_error);
        if error {
            line.update(cx, |line, cx| line.update(cx, |m, now| m.dismiss(now)));
        }
        error
    }
}
