//! The Flash to drive zip probe: asked when a menu or keyboard sheet opens on a zip, never per cursor step.
use super::{discovery::APPLICATIONS_WAIT_MS, join::Captured};
use crate::{navigation::history::join, state::Shell, window::pane::PaneHost};
use flea::{
    jsondoc::Json,
    protocol::RowFacts,
    ui_logic_archive_flash::wire::{flash_image_request, parse_flashimage},
    ui_logic_context_menus::rows,
};
use gpui::{Context, Window};
use std::time::Duration;

/// One side's asked zip and the image member its answer named.
#[derive(Default)]
pub(crate) struct ZipProbe {
    // The asked zip's folder, name, size and mtime, so a zip rewritten in place asks again.
    asked: Option<(String, String, u64, i64)>,
    path: String,
    // The probe path the currently held menu is waiting on, separate from the cursor's row_name.
    wait_path: String,
    member: String,
    pending: bool,
}

impl ZipProbe {
    /// The member Flash to drive reads for the row at this path; empty unless the answer was for that path.
    pub(crate) fn member_for(&self, path: &str) -> &str {
        if self.path == path {
            &self.member
        } else {
            ""
        }
    }

    /// Drops an unanswered probe so reopening the menu retries instead of sticking on a dropped job.
    pub(crate) fn clear_pending(&mut self) {
        self.wait_path.clear();
        if self.pending {
            self.asked = None;
            self.path.clear();
            self.member.clear();
            self.pending = false;
        }
    }
}

fn target_at(host: &PaneHost, index: usize) -> Option<(&str, &RowFacts)> {
    let row = host.pane.held.row(index).filter(|row| !row.dir)?;
    // rows::image_kind names a zip by this suffix alone, compared here without the lowercase copy it makes.
    let zip = row
        .name
        .rsplit_once('.')
        .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("zip"));
    zip.then(|| (host.search.owner.session.base_of(&host.path), row))
}

// Ops.js zipTarget: the one marked row, else the cursor row, when it is a zip file.
fn target(host: &PaneHost) -> Option<(&str, &RowFacts)> {
    let index = match host.selected.as_slice() {
        [] if host.pane.held.total > 0 => host.pane.cursor,
        [one] => *one,
        _ => return None,
    };
    target_at(host, index)
}

impl Shell {
    /// Asks once for the pane's current target zip when a menu or keyboard sheet opens.
    pub(crate) fn check_menu_zip(&mut self, side: usize) {
        self.check_menu_zip_row(side, None);
    }

    fn check_menu_zip_row(&mut self, side: usize, row: Option<usize>) {
        let Some(host) = self.panes[side].as_ref().filter(|host| !host.pane.busy()) else {
            return;
        };
        let Some(backend) = &host.backend else {
            return;
        };
        let found = match row {
            Some(index) => target_at(host, index),
            None => target(host),
        };
        let probe = &mut self.menu.zip[side];
        let same = match (&probe.asked, found) {
            (None, None) => true,
            (Some((base, name, size, mtime)), Some((at, row))) => {
                base == at && *name == row.name && *size == row.size && *mtime == row.mtime
            }
            _ => false,
        };
        if same && !probe.pending {
            return;
        }
        probe.member.clear();
        probe.pending = false;
        probe.asked =
            found.map(|(base, row)| (base.to_owned(), row.name.clone(), row.size, row.mtime));
        probe.path = found.map_or_else(String::new, |(base, row)| join(base, &row.name));
        if !probe.path.is_empty() {
            if backend.line(flash_image_request(&probe.path)).is_ok() {
                probe.pending = true;
            } else {
                probe.asked = None;
            }
        }
    }

    /// Starts the zip probe for an opening menu and holds drawing briefly so Flash to drive never jumps in under the pointer.
    pub(crate) fn arm_menu_zip_wait(
        &mut self,
        side: usize,
        capture: &Captured,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu.zip_waiting = false;
        self.menu.zip[side].wait_path.clear();
        if capture.background || capture.target.is_some() || capture.rows.len() != 1 {
            return;
        }
        self.check_menu_zip_row(side, Some(capture.rows[0]));
        let waiting = self.menu.zip[side].pending && !self.menu.zip[side].path.is_empty();
        if !waiting {
            return;
        }
        self.menu.zip[side].wait_path = self.menu.zip[side].path.clone();
        self.menu.zip_waiting = true;
        let id = capture.id;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(APPLICATIONS_WAIT_MS))
                .await;
            let _ = cx.update(|window, cx| {
                this.update(cx, |shell, cx| {
                    if shell.menu.zip_waiting
                        && shell.menu.captured.as_ref().is_some_and(|c| c.id == id)
                    {
                        shell.menu.zip_waiting = false;
                        shell.menu.zip[side].wait_path.clear();
                        shell.zip_wait_over(window, cx);
                    }
                })
            });
        })
        .detach();
    }

    // Draws the held menu, or runs the flashDrive choice activate_menu held for this look.
    fn zip_wait_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_menu(window, cx);
        self.activate_menu(window, cx);
    }

    /// Drops a pending menu zip probe when another flashimage request (such as Flash view) replaces the backend slot.
    pub(crate) fn note_flash_image_sent(
        &mut self,
        side: usize,
        line: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let probe = &mut self.menu.zip[side];
        if !probe.pending || !line.contains(r#""c":"flashimage""#) {
            return;
        }
        if !probe.path.is_empty() && line == flash_image_request(&probe.path) {
            return;
        }
        probe.clear_pending();
        if self
            .menu
            .captured
            .as_ref()
            .is_some_and(|capture| capture.side == side)
            && std::mem::take(&mut self.menu.zip_waiting)
        {
            self.zip_wait_over(window, cx);
        }
    }

    /// Ops.js noteZip: only the answer for the current target lands, and only a lone image member arms Flash to drive.
    pub(crate) fn note_menu_zip(
        &mut self,
        side: usize,
        reply: &Json,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let probe = &mut self.menu.zip[side];
        let Some(image) = parse_flashimage(reply, &probe.path).filter(|_| !probe.path.is_empty())
        else {
            return;
        };
        probe.pending = false;
        let leaf = probe.path.rsplit('/').next().unwrap_or_default();
        probe.member = if image.kind == "zip" && rows::is_disk_image(leaf, &image.member) {
            image.member
        } else {
            String::new()
        };
        let path = probe.path.clone();
        let member = probe.member.clone();
        let finished_wait = probe.wait_path == path;
        if finished_wait {
            probe.wait_path.clear();
        }
        if probe.member.is_empty() {
            // Never cache a failed, timed-out, or empty look: reopening the menu retries once a server recovers.
            probe.asked = None;
            probe.path.clear();
        }
        let capture_matches = self
            .menu
            .captured
            .as_ref()
            .is_some_and(|capture| capture.side == side && capture.target.is_none());
        // An undrawn menu or the palette takes the answer; a drawn menu keeps its rows so nothing jumps under the pointer.
        let waiting = capture_matches
            && (self.menu.zip_waiting
                || self.palette_menu_held(cx)
                || (!self.menu.presentation.pointer_menu
                    && self
                        .menu
                        .captured
                        .as_ref()
                        .is_some_and(|capture| !capture.ready)));
        // A search row's name is relative to the search base, so the whole path names the row, as facts.rs reads it.
        let row = self.panes[side].as_ref().map(|host| {
            join(
                host.search.owner.session.base_of(&host.path),
                &self.menu.context.row_name,
            )
        });
        if waiting && row.as_deref() == Some(path.as_str()) {
            self.menu.context.flash_zip_member = member;
        }
        if self.settings.sheet.is_some() {
            self.refresh_sheet_sources(cx);
        }
        // Release the wait whenever the probed row finishes, even when cursor row_name differs (e.g. a marked zip).
        if capture_matches && finished_wait && std::mem::take(&mut self.menu.zip_waiting) {
            self.zip_wait_over(window, cx);
        }
    }
}
