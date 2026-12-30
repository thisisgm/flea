//! Queued key buffer state and last-painted snapshot tracking for same-folder re-lists.
use crate::tui::{
    input::Key,
    model::Model,
    relist::{target_snapshot, TargetSnapshot},
    render::DrawnSurface,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) struct QueuedKey {
    pub(super) key: Key,
    pub(super) at: Instant,
    pub(super) target: Option<TargetSnapshot>,
}

#[derive(Default)]
pub(super) enum QueuedJump {
    #[default]
    Inherit,
    None,
    Typing(Box<crate::tui::editor::Editor>),
    Standing(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum JumpWait {
    #[default]
    Idle,
    AwaitingReply,
}

#[derive(Clone, PartialEq, Eq)]
struct PaintedFrame {
    surface: DrawnSurface,
    rows_rev: u64,
    path: PathBuf,
    cursor: usize,
    eligible: bool,
    snapshot: Option<TargetSnapshot>,
}

#[derive(Default)]
enum Painted {
    #[default]
    Untracked,
    Tracked(Option<PaintedFrame>),
}

#[derive(Default)]
pub(in crate::tui) struct Input {
    pub(super) active: bool,
    pub(super) keys: VecDeque<QueuedKey>,
    pub(super) queued_editor: Option<&'static str>,
    pub(super) queued_prefix: Option<String>,
    pub(super) queued_jump: QueuedJump,
    pub(super) jump_wait: JumpWait,
    painted: Painted,
    pub(super) before_target: Option<TargetSnapshot>,
    pub(super) target_moved: bool,
    pub(super) locate_pending: bool,
}

impl Input {
    pub(in crate::tui) fn start(&mut self, same_folder: bool) {
        self.start_with(same_folder, None);
    }

    pub(in crate::tui) fn start_with(
        &mut self,
        same_folder: bool,
        before_target: Option<TargetSnapshot>,
    ) {
        self.active = same_folder;
        self.before_target = same_folder.then_some(before_target).flatten();
        self.target_moved = false;
        self.locate_pending = false;
        self.jump_wait = JumpWait::Idle;
        if !same_folder {
            self.clear_keys();
        }
    }

    pub(in crate::tui) fn track_paint(&mut self) {
        self.painted = Painted::Tracked(None);
    }

    fn note_painted_hidden(&mut self) {
        self.before_target = None;
        self.painted = Painted::Tracked(None);
    }

    fn painted_matches(
        &self,
        surface: DrawnSurface,
        rows_rev: u64,
        path: &Path,
        cursor: usize,
        eligible: bool,
    ) -> bool {
        matches!(
            &self.painted,
            Painted::Tracked(Some(frame))
                if frame.surface == surface
                    && frame.rows_rev == rows_rev
                    && frame.path == path
                    && frame.cursor == cursor
                    && frame.eligible == eligible
        )
    }

    fn set_painted(&mut self, frame: PaintedFrame) {
        self.painted = Painted::Tracked(Some(frame));
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.before_target = None;
        if matches!(self.painted, Painted::Tracked(_)) {
            self.painted = Painted::Tracked(None);
        }
    }

    pub(in crate::tui) fn painted_target(&self) -> Option<Option<TargetSnapshot>> {
        match &self.painted {
            Painted::Untracked => None,
            Painted::Tracked(frame) => {
                Some(frame.as_ref().and_then(|frame| frame.snapshot.clone()))
            }
        }
    }

    pub(in crate::tui) fn can_arm_direct(&self, action: &str) -> bool {
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                matches!(action, "pasteArm" | "cursorFirstArm")
                    || frame.surface == DrawnSurface::Rows
            }
        }
    }

    pub(in crate::tui) fn can_act_on_rows(&self, action: &str) -> bool {
        let needs_listing = matches!(action, "paste" | "movePaste");
        let needs_rows = matches!(
            action,
            "trash"
                | "trashArm"
                | "deletePermanently"
                | "rename"
                | "cut"
                | "copy"
                | "duplicate"
                | "editFile"
        );
        if !needs_listing && !needs_rows {
            return true;
        }
        match &self.painted {
            Painted::Untracked => true,
            Painted::Tracked(None) => false,
            Painted::Tracked(Some(frame)) => {
                needs_listing || frame.surface == DrawnSurface::Rows
            }
        }
    }

    pub(in crate::tui) fn is_active(&self) -> bool {
        self.active
    }

    pub(in crate::tui) fn preserved_before_target(&self) -> Option<TargetSnapshot> {
        (!self.target_moved)
            .then(|| self.before_target.clone())
            .flatten()
    }

    pub(in crate::tui) fn set_locate_pending(&mut self, pending: bool) {
        self.locate_pending = pending;
    }

    pub(in crate::tui::relist) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub(super) fn clear_keys(&mut self) {
        self.keys.clear();
        self.queued_editor = None;
        self.queued_prefix = None;
        self.queued_jump = QueuedJump::Inherit;
        self.jump_wait = JumpWait::Idle;
    }

    #[cfg(test)]
    fn painted_snapshot_ptr(&self) -> Option<*const u8> {
        match &self.painted {
            Painted::Tracked(Some(frame)) => frame.snapshot.as_ref().map(TargetSnapshot::path_ptr),
            _ => None,
        }
    }
}

impl Model {
    pub(in crate::tui) fn track_paint(&mut self) {
        self.relist.input.track_paint();
    }

    pub(in crate::tui) fn note_painted_surface(&mut self, surface: DrawnSurface) {
        if surface == DrawnSurface::Hidden {
            self.relist.input.note_painted_hidden();
            return;
        }
        let eligible = surface == DrawnSurface::Rows
            && self.selected.is_empty()
            && self.rows.contains_key(&self.cursor)
            && !crate::tui::trashview::hides(self)
            && crate::tui::contents::displayed_operable(self, self.cursor);
        if self.relist.input.painted_matches(
            surface,
            self.rows_rev,
            &self.path,
            self.cursor,
            eligible,
        ) {
            return;
        }
        let snapshot = eligible.then(|| target_snapshot(self)).flatten();
        self.relist.input.set_painted(PaintedFrame {
            surface,
            rows_rev: self.rows_rev,
            path: self.path.clone(),
            cursor: self.cursor,
            eligible,
            snapshot,
        });
    }

    #[cfg(test)]
    pub(in crate::tui) fn note_painted(&mut self) {
        let surface = if self.columns < 12 || self.body_cells == 0 {
            DrawnSurface::Hidden
        } else if self.has_drawable_rows() {
            DrawnSurface::Rows
        } else {
            DrawnSurface::Listing
        };
        self.note_painted_surface(surface);
    }

    #[cfg(test)]
    fn has_drawable_rows(&self) -> bool {
        let body = self.body_cells;
        let row_height = crate::tui::contents::row_height(self);
        let error = self.error_rows(self.columns.saturating_sub(2), body);
        let visible_body = body.saturating_sub(error.len());
        let max_slots = (body / row_height).min(visible_body.div_ceil(row_height));
        let mut drew_any = false;
        let mut drew_cursor = false;
        for &index in self.visible().iter().take(max_slots) {
            if self.rows.contains_key(&index) {
                drew_any = true;
                if index == self.cursor {
                    drew_cursor = true;
                }
            }
        }
        drew_cursor || (!self.selected.is_empty() && drew_any)
    }

    pub(in crate::tui) fn clear_painted(&mut self) {
        self.relist.input.clear_painted();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsondoc::{self, Json};
    use crate::tui::{keymap::Map, render, theme::Theme, wire};
    use std::time::Duration;

    #[test]
    fn screen_drawn_surface_and_note_painted_reuse_snapshot() {
        let (mut wire, reader) = wire::echo_wire();
        let mut m = Model::new(PathBuf::from("/w"), &Json::Null);
        m.track_paint();
        m.open(PathBuf::from("/w"), &mut wire).unwrap();
        m.receive(jsondoc::parse(r#"{"t":"listed","path":"/w","listing":1,"n":1}"#).unwrap(), &mut wire).unwrap();
        m.receive(
            jsondoc::parse(r#"{"t":"rows","listing":1,"start":0,"rows":[{"n":"a.txt","source":"1:10:32768"}]}"#).unwrap(),
            &mut wire,
        ).unwrap();

        let theme = Theme::from_text("");
        let map = Map::load();
        let now = Instant::now();
        let mut screen = render::Screen::new();
        let mut out = Vec::new();

        m.resize_body(render::body_height(24));
        m.columns = 80;
        screen.draw_to(&m, &theme, &map, render::TerminalSize { columns: 80, lines: 24 }, Duration::ZERO, now, &mut out).unwrap();
        assert_eq!(screen.drawn_surface(), DrawnSurface::Rows);
        m.note_painted_surface(screen.drawn_surface());
        let first_ptr = m.relist.input.painted_snapshot_ptr().expect("snapshot recorded");

        // Unchanged draw attempt reuses the exact snapshot allocation.
        m.note_painted_surface(screen.drawn_surface());
        assert_eq!(m.relist.input.painted_snapshot_ptr(), Some(first_ptr));

        // Undersized 80x4 notice reports Hidden and clears tracked snapshot.
        out.clear();
        m.resize_body(render::body_height(4));
        screen.draw_to(&m, &theme, &map, render::TerminalSize { columns: 80, lines: 4 }, Duration::ZERO, now, &mut out).unwrap();
        assert_eq!(screen.drawn_surface(), DrawnSurface::Hidden);
        m.note_painted_surface(screen.drawn_surface());
        assert_eq!(m.relist.input.painted_snapshot_ptr(), None);
        assert!(!m.relist.input.can_arm_direct("trashArm"));
        assert!(!m.relist.input.can_arm_direct("pasteArm"));

        // Empty folder at 80x24 reports Listing: allows pasteArm, refuses trashArm.
        m.receive(jsondoc::parse(r#"{"t":"listed","path":"/w","listing":2,"n":0}"#).unwrap(), &mut wire).unwrap();
        m.resize_body(render::body_height(24));
        out.clear();
        screen.draw_to(&m, &theme, &map, render::TerminalSize { columns: 80, lines: 24 }, Duration::ZERO, now, &mut out).unwrap();
        assert_eq!(screen.drawn_surface(), DrawnSurface::Listing);
        m.note_painted_surface(screen.drawn_surface());
        assert!(!m.relist.input.can_arm_direct("trashArm"));
        assert!(m.relist.input.can_arm_direct("pasteArm"));

        screen.clear();
        assert_eq!(screen.drawn_surface(), DrawnSurface::Hidden);
        wire::finish(wire, reader);
    }
}
