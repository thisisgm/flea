//! The footer shares space with the message line that currently owns it.
use super::Footer;
use crate::g2::status_feedback::line::{Drawn, MessageLine};
use crate::state::Shell;
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{Context, WeakEntity};

impl Footer {
    pub(super) fn jobs_disk_cap(zone: f32, available: f32) -> f32 {
        zone.max((available - zone).floor())
    }

    pub(super) fn disk_zone(
        &self,
        measured: f32,
        available: f32,
        with_jobs: bool,
        cx: &gpui::App,
    ) -> f32 {
        if with_jobs {
            // Keep the disk label in place across job notices, leaving a zone for the controls.
            let cap = Self::jobs_disk_cap(self.zone_width, available);
            return self.zone_width.max(measured.ceil().min(cap));
        }
        // Reserve the centre while an external producer owns it.
        if measured <= self.zone_width
            || self.external_line.is_some()
            || self.line.read(cx).drawn() != &Drawn::default()
        {
            return self.zone_width;
        }
        self.zone_width.max(measured.ceil().min(available.floor()))
    }
}

pub(super) fn note(shell: &mut Shell, text: &str, cx: &mut Context<Shell>) {
    shell.status_owned_note(text, cx);
}

impl Shell {
    pub(crate) fn status_owned_note(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> (WeakEntity<MessageLine>, u64) {
        self.sync_footer_owner(cx);
        let footer = self.footer(cx);
        let line = footer.read_with(cx, |footer, _| footer.message_line());
        let serial = line.update(cx, |line, cx| {
            line.update(cx, |messages, now| {
                messages.say(text, false, "", Hint::None, now);
                messages.notice_serial()
            })
        });
        (line.downgrade(), serial)
    }
}

pub(super) struct Snapshot {
    pub path: String,
    pub kind: crate::pane::states::Kind,
    pub total: usize,
    pub selected: usize,
    pub counts: gpui::SharedString,
    pub compact_counts: Option<gpui::SharedString>,
    pub filesystem: super::filesystem::DiskLabel,
    pub width: f32,
    pub revision: u64,
    pub catalog: std::sync::Arc<flea::i18n::I18n>,
    pub probe: Option<crate::visual::Probe>,
    pub search: String,
    pub search_running: bool,
    pub line: PaneLine,
}

#[derive(PartialEq)]
pub(super) struct PaneLine {
    pub state_message: String,
    pub retry: String,
    pub scan_errors: [Option<u64>; 2],
}

pub(super) fn sync(
    footer: &gpui::Entity<super::Footer>,
    next: Snapshot,
    cx: &mut gpui::App,
) -> bool {
    let drawn = footer.read(cx);
    let changed = drawn.path != next.path
        || drawn.total != next.total
        || drawn.selected != next.selected
        || drawn.kind != next.kind
        || drawn.counts != next.counts
        || drawn.compact_counts != next.compact_counts
        || drawn.filesystem != next.filesystem.full
        || drawn.disk_capacity != next.filesystem.capacity
        || drawn.width != next.width
        || drawn.revision != next.revision;
    let search = drawn.search != next.search || drawn.search_running != next.search_running;
    let line = drawn.pane_line.as_ref() != Some(&next.line);
    if !(changed || search || line || drawn.probe != next.probe) {
        return false;
    }
    footer.update(cx, |footer, cx| {
        if changed || search || line {
            footer.line.update(cx, |line, cx| {
                if footer.revision != next.revision {
                    line.translated(next.catalog, cx);
                }
                if changed {
                    let arm = line.update(cx, |m, now| m.set_path(&next.path, now));
                    if let Some(arm) = arm {
                        cx.emit(crate::g2::status_feedback::line::ArmLost(arm));
                    }
                }
                let waiting = next.kind == crate::pane::states::Kind::Waiting;
                line.set_pane_state(&next.line.state_message, waiting, next.line.scan_errors, cx);
                line.set_retry_line(&next.line.retry, cx);
                if search {
                    line.update(cx, |m, now| {
                        m.set_search_status(&next.search, next.search_running, now)
                    });
                }
            });
        }
        footer.path = next.path;
        footer.total = next.total;
        footer.selected = next.selected;
        footer.kind = next.kind;
        footer.counts = next.counts;
        footer.compact_counts = next.compact_counts;
        footer.width = next.width;
        footer.filesystem = next.filesystem.full;
        footer.disk_capacity = next.filesystem.capacity;
        footer.probe = next.probe;
        footer.zone_width = ((next.width - 28.).max(0.) / 3.).round();
        footer.search = next.search;
        footer.search_running = next.search_running;
        footer.pane_line = Some(next.line);
        footer.revision = next.revision;
    });
    true
}
