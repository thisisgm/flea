//! Resolve the rename target and open its editor on the listing or neighbour column.
use super::{join, leaf, Edit, Shell};
use crate::{
    columns::{geometry::Slot, TrackRows},
    g2::context_menus::join::Captured,
    path::entry::Entry,
};
use flea::ui_logic_file_ops::lines;
use gpui::{Context, Window};

impl Shell {
    /// Opens the inline editor for one row or the bulk card for several marked rows.
    pub(crate) fn rename_open(
        &mut self,
        side: usize,
        menu: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        // Ops.js startRename: a request still out keeps its editor.
        if self
            .rename
            .edit
            .as_ref()
            .is_some_and(|edit| edit.pending.is_some())
        {
            return true;
        }
        let marked = host.visible_marks();
        if marked.len() > 1 {
            return self.bulk_rename_ask(side, marked, cx);
        }
        let index = host.pane.cursor;
        if !host.row_shown(index) {
            let said = self.locale.catalog.tr("filter.row_hidden");
            self.rename_say(said, false, cx);
            return true;
        }
        let Some(row) = host.pane.held.row(index).filter(|_| !host.pane.busy()) else {
            if menu == 0 && self.open_unloaded_cursor(side, "rename", window, cx) {
                return true;
            }
            let said = lines::no_target(&self.locale.catalog, index as i64, false);
            self.rename_say(said, false, cx);
            return true;
        };
        let source = join(host.pane.path(), &row.name);
        let identity = row.source.clone();
        let virtual_source = host
            .backend
            .as_ref()
            .is_some_and(|backend| backend.plugin_active());
        // The editor uses the lossy spelling while the source keeps the exact bytes.
        let name = flea::bytename::display(leaf(&row.name)).into_owned();
        let mut entry = Entry::default();
        entry.begin(&name);
        // The stem alone, which is the part a rename usually changes.
        let cut = name.rfind('.').filter(|&at| at > 0).unwrap_or(name.len());
        entry.move_to(0);
        entry.select_to(cut);
        if menu == 0 && identity.is_none() && !virtual_source {
            return self.rename_capture(side, source, entry, cx);
        }
        self.rename.neighbour = None;
        self.user_keys.goto.cancel();
        self.rename.edit = Some(Edit {
            side,
            index,
            listing: host.pane.held.listing,
            source,
            identity,
            name,
            menu,
            entry,
            error: String::new(),
            pending: None,
            line: Default::default(),
        });
        self.cancel_pending_input();
        if let Some(host) = self.panes[side].as_mut()
            && host.input.scroll_cursor == crate::input::ScrollCursor::Keep
            && let Some(view) = host.input.shown.view_of(index)
        {
            host.pane.reveal_view(view);
        }
        self.focus_pane(side, cx);
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(crate) fn rename_menu_target(
        &mut self,
        capture: &Captured,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = &capture.target else { return };
        let Some(host) = self.panes[capture.side].as_ref() else {
            return;
        };
        let source = crate::navigation::history::join(&capture.path, &row.name);
        let shown = flea::bytename::display(&row.name).into_owned();
        let mut entry = Entry::default();
        entry.begin(&shown);
        let cut = shown.rfind('.').filter(|&at| at > 0).unwrap_or(shown.len());
        entry.move_to(0);
        entry.select_to(cut);
        self.rename.neighbour = Some((capture.path.clone(), row.name.clone()));
        self.user_keys.goto.cancel();
        self.rename.edit = Some(Edit {
            side: capture.side,
            index: 0,
            listing: host.pane.held.listing,
            source,
            identity: row.source.clone(),
            name: shown,
            menu: capture.id,
            entry,
            error: String::new(),
            pending: None,
            line: Default::default(),
        });
        self.cancel_pending_input();
        self.focus_pane(capture.side, cx);
        window.focus(&self.focus, cx);
        self.rename_sync_gate(window, cx);
        cx.notify();
    }

    pub(crate) fn rename_neighbour_row(&self, side: usize) -> Option<(Slot, usize, bool)> {
        let (base, name) = self.rename.neighbour.as_ref()?;
        let edit = self.rename.edit.as_ref().filter(|edit| edit.side == side)?;
        let host = self.panes[side]
            .as_ref()
            .filter(|host| host.pane.held.listing == edit.listing)?;
        let track = host
            .columns
            .as_ref()?
            .area
            .tracks()
            .iter()
            .find(|track| track.path == *base && track.enabled)?;
        let TrackRows::Peek(rows) = &track.rows else {
            return None;
        };
        rows.iter()
            .enumerate()
            .find(|(_, row)| row.name == *name)
            .map(|(index, row)| (track.slot, index, row.dir))
    }
}

impl Shell {
    pub(super) fn rename_neighbour_landed(
        &mut self,
        side: usize,
        source: &str,
        destination: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved = destination.and_then(|destination| {
            let host = self.panes[side].as_ref()?;
            let suffix = std::path::Path::new(&host.path).strip_prefix(source).ok()?;
            let path = if suffix.as_os_str().is_empty() {
                std::path::PathBuf::from(destination)
            } else {
                std::path::Path::new(destination).join(suffix)
            }
            .to_string_lossy()
            .into_owned();
            let select = host
                .pane
                .held
                .row(host.pane.cursor)
                .map(|row| crate::navigation::history::join(&path, &row.name));
            Some((path, select))
        });
        self.rename_sync_gate(window, cx);
        if let Some(columns) = self.panes[side]
            .as_mut()
            .and_then(|host| host.columns.as_mut())
        {
            columns.area.peeks = Default::default();
        }
        // Renaming an ancestor moves the open directory itself; follow its new path and cursor name.
        if let Some((path, select)) = moved {
            if let Some(host) = self.panes[side].as_mut() {
                host.nav.pending_select = select;
            }
            let _ = self.step(
                side,
                crate::window::navigate::Step::OpenPlace(path),
                window,
                cx,
            );
        }
        self.sync_columns(window, cx);
        cx.notify();
    }
}
