//! Selection and menu entry points retain the opener transaction owner.
use super::*;

impl Shell {
    pub(in crate::window::dispatch::opener) fn open_selection(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        // A mark on the cursor row alone is Enter's own open; any other mark set opens as the selection.
        if host.selected.is_empty() || host.selected.as_slice() == [host.pane.cursor] {
            return false;
        }
        if host.pane.busy() || host.stopped {
            return true;
        }
        if self.opener_busy(side, cx) {
            return true;
        }
        let host = self.panes[side].as_ref().unwrap();
        let mut rows =
            flea::ui_logic_listing_filter::keep(&host.selected, host.filter.shown.as_deref());
        rows.sort_unstable();
        rows.dedup();
        if rows.is_empty() {
            return true;
        }
        if rows.len() > MAX_MARKED {
            let failed = failed_text(&self.locale.catalog);
            self.opener_say(side, failed, true, cx);
            return true;
        }
        // A loaded folder or archive refuses a batch up front; one marked row resolves first, so an archive reaches Quick Look.
        if let Some(refusal) = rows.iter().filter(|_| rows.len() > 1).find_map(|&index| {
            host.pane.held.row(index).and_then(|row| {
                if row.dir {
                    Some(OpenRefusal::FolderWithFiles)
                } else if quick_look_kind(&row.icon, &row.name, false) == State::Archive
                    && !row.name.to_ascii_lowercase().ends_with(".appimage")
                {
                    Some(OpenRefusal::Archives)
                } else {
                    None
                }
            })
        }) {
            self.opener_refused(side, refusal, cx);
            return true;
        }
        let listing = host.pane.held.listing;
        let path = host.pane.path().to_owned();
        let cursor = host.pane.cursor;
        self.menu.sequence += 1;
        let id = self.menu.sequence;
        let indices = rows
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",");
        self.opener[side].pending = Some(Pending::Selection {
            id,
            listing,
            path,
            rows,
            kind: None,
        });
        self.opener_request(side, format!(r#"{{"c":"menuaction","op":"snapshot","id":{id},"listing":{listing},"rows":[{indices}],"cursor":{cursor}}}"#), cx);
        self.opener_watch(side, id, window, cx);
        true
    }

    // A resolution the backend never answers releases the lane instead of holding every later open.
    pub(super) fn opener_watch(
        &mut self,
        side: usize,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.opener[side].wait = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(RESOLVE_TIMEOUT).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.opener[side].pending.as_ref().map(Pending::id) == Some(id) {
                    shell.open_selection_end(side, id, cx);
                    shell.opener_refused(side, OpenRefusal::NotLoaded, cx);
                }
            });
        }));
    }

    pub(in crate::window::dispatch::opener) fn open_menu_selection(
        &mut self,
        chosen: &Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = chosen.captured.side;
        let current = self.panes[side].as_ref().is_some_and(|host| {
            !host.pane.busy()
                && !host.stopped
                && host.pane.held.listing == chosen.captured.listing
                && (chosen.captured.target.is_some() || host.pane.path() == chosen.captured.path)
        });
        if current && chosen.captured.ready && !chosen.paths.is_empty() {
            self.open_paths(side, chosen.paths.clone(), true, window, cx);
        }
    }

    /// The menu's Open on one validated path: an archive goes to Quick Look on its own row, any other file to flea --open.
    pub(in crate::window::dispatch::opener) fn open_menu_target(
        &mut self,
        chosen: &Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = chosen.captured.side;
        let idle = self.panes[side]
            .as_ref()
            .is_some_and(|host| !host.stopped && !host.pane.busy());
        let [target] = chosen.paths.as_slice() else {
            return;
        };
        if !idle || !chosen.captured.ready {
            return;
        }
        if self.extract_opened(side, target, window, cx) {
            return;
        }
        // The cursor's own file keeps Enter's path.
        if let Some((path, archive)) = file_row(self, side).filter(|(path, _)| path == target) {
            self.open_cursor_file(side, path, archive, window, cx);
            return;
        }
        if chosen.captured.target.is_some() && archive_path(target) {
            self.navigate_menu_action(
                side,
                chosen.captured.path.clone(),
                "preview",
                Some(target.clone()),
                window,
                cx,
            );
            return;
        }
        match chosen.captured.rows.first() {
            Some(&index) if chosen.captured.target.is_none() && archive_path(target) => self
                .wait_for_open_row(
                    side,
                    index,
                    RowOpen::Archive {
                        target: target.clone(),
                        close: false,
                        rows: self.panes[side]
                            .as_ref()
                            .map(|host| host.selected.clone())
                            .unwrap_or_default(),
                    },
                    window,
                    cx,
                ),
            _ => self.open_file(side, target.clone(), window, cx),
        }
    }
}

impl Shell {
    pub(crate) fn open_unloaded_cursor(
        &mut self,
        side: usize,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        let index = host.pane.cursor;
        let generation = host.search_scene().map(|(generation, _)| generation);
        if host.input.scroll_cursor != crate::input::ScrollCursor::Keep
            || index >= host.pane.held.total
            || host.input.shown.view_of(index).is_none()
            || host.pane.held.row(index).is_some()
            || host
                .search
                .owner
                .matches
                .known_inoperable(host.pane.held.listing, index)
            || (host.search.owner.active()
                && (generation.is_none() || host.search.owner.session.leaving))
            || host.pane.busy()
            || host.stopped
            || !self.enter_replay_open(window, cx)
        {
            return false;
        }
        let action = CursorOpen {
            action,
            selection: host.input.selection.snapshot.clone(),
            shown: host.filter.shown.clone(),
            generation,
        };
        self.wait_for_open_row(side, index, RowOpen::Cursor(action), window, cx);
        true
    }

    fn opener_busy(&mut self, side: usize, cx: &mut Context<Self>) -> bool {
        let busy = self.opener[side].pending.is_some() || self.opener[side].guard.pending();
        if busy {
            self.opener_say(side, busy_text(&self.locale.catalog), false, cx);
        }
        busy
    }

    fn wait_for_open_row(
        &mut self,
        side: usize,
        index: usize,
        action: RowOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.opener_busy(side, cx) {
            return;
        }
        let Some(host) = self.panes[side].as_ref() else {
            return;
        };
        self.menu.sequence += 1;
        let id = self.menu.sequence;
        self.opener[side].pending = Some(Pending::Row {
            id,
            listing: host.pane.held.listing,
            path: host.pane.path().to_owned(),
            index,
            action,
        });
        self.opener_watch(side, id, window, cx);
        self.reveal_open_row(side, index, window, cx);
    }

    pub(super) fn reveal_open_row(
        &mut self,
        side: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.panes[side].as_mut() {
            host.pane.cursor = index;
            let view = host.input.shown.view_of(index).unwrap_or(index);
            host.pane.reveal_view(view);
        }
        self.opener_row_ready(side, window, cx);
        cx.notify();
    }

    // Wait for the existing bounded row request before replaying the cursor action.
    pub(crate) fn opener_row_ready(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Pending::Row {
            id,
            listing,
            path,
            index,
            action,
        }) = self.opener[side].pending.as_ref()
        else {
            return;
        };
        let (id, index) = (*id, *index);
        let owns_input =
            matches!(action, RowOpen::Archive { .. }) || self.enter_replay_open(window, cx);
        let Some(host) = self.panes[side].as_mut() else {
            self.open_selection_end(side, id, cx);
            return;
        };
        if side != self.focus_side
            || !owns_input
            || host.stopped
            || host.pane.busy()
            || host.pane.held.listing != *listing
            || host.pane.path() != path
            || host.pane.cursor != index
            || !match action {
                RowOpen::Cursor(request) => request.current(host),
                RowOpen::Archive { rows, .. } => host.selected == *rows,
            }
        {
            self.open_selection_end(side, id, cx);
            return;
        }
        if index >= host.pane.held.total {
            self.open_selection_end(side, id, cx);
            self.opener_refused(side, OpenRefusal::NotLoaded, cx);
            return;
        }
        let Some(row) = host.pane.held.row(index) else {
            let wanted = host.pane.wanted_window_in(host.filter.shown.as_deref());
            if let (Some((start, count)), Some(backend)) = (wanted, host.backend.as_ref())
                && backend.window(start, count).is_err()
            {
                self.open_selection_end(side, id, cx);
                self.opener_refused(side, OpenRefusal::NotLoaded, cx);
            }
            return;
        };
        let action = match action {
            RowOpen::Cursor(request)
                if host.search.owner.cursor_match_ready(*listing, index, row) =>
            {
                request.action
            }
            RowOpen::Cursor(_) => {
                self.open_selection_end(side, id, cx);
                return;
            }
            RowOpen::Archive { target, .. }
                if !row.dir && join(host.pane.path(), &row.name) == *target =>
            {
                "preview"
            }
            RowOpen::Archive { .. } => {
                self.open_selection_end(side, id, cx);
                self.opener_refused(side, OpenRefusal::NotLoaded, cx);
                return;
            }
        };
        self.open_selection_end(side, id, cx);
        if action == "menu" {
            self.cursor_menu_key(window, cx);
        } else {
            self.dispatch(
                Order::Action(ActionEvent::bare(action, Keys::Listing)),
                window,
                cx,
            );
        }
    }

    pub(crate) fn retire_cursor_waits(&mut self, cx: &mut Context<Self>) {
        for side in 0..self.opener.len() {
            if let Some(Pending::Row {
                id,
                action: RowOpen::Cursor(_),
                ..
            }) = self.opener[side].pending.as_ref()
            {
                self.open_selection_end(side, *id, cx);
            }
        }
    }
}

impl CursorOpen {
    fn current(&self, host: &crate::window::pane::PaneHost) -> bool {
        fn same(left: &Option<std::rc::Rc<[usize]>>, right: &Option<std::rc::Rc<[usize]>>) -> bool {
            match (left, right) {
                (Some(left), Some(right)) => std::rc::Rc::ptr_eq(left, right),
                (None, None) => true,
                _ => false,
            }
        }

        same(&self.selection, &host.input.selection.snapshot)
            && same(&self.shown, &host.filter.shown)
            && self.generation == host.search_scene().map(|(generation, _)| generation)
            && !host.search.owner.session.leaving
            && (self.action != "open"
                || host.selected.is_empty()
                || host.selected.as_slice() == [host.pane.cursor])
    }
}

impl Pending {
    pub(super) fn id(&self) -> u64 {
        match self {
            Self::Selection { id, .. } | Self::Row { id, .. } => *id,
        }
    }
}
