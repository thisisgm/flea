//! Navigation steps routed to one pane's navigator and executed on its backend, never on a frame.
use crate::{
    navigation::{watch::Gate, CreationTarget, Refusal},
    state::Shell,
};
use gpui::{Context, Window};

#[path = "navigate_commands.rs"]
mod commands;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Open(String),
    OpenCursor,
    OpenPlace(String),
    Back,
    Forward,
    MouseBack,
    Up,
    Refresh(Option<String>),
    RefreshCreated(CreationTarget),
    /// The re-list an operation's result owes: it supersedes a re-read in flight and lands on the first row with nothing marked.
    Fresh,
    /// The re-read that keeps the cursor's row and its marks by name, with no reload notice.
    Reread,
    Reload,
    Retry,
    SortColumn(String),
    SortNext,
    SortReverse,
    ForgetSort,
}

impl Shell {
    pub fn step(
        &mut self,
        side: usize,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, Refusal> {
        if self.lifecycle.phase() != super::lifecycle::Phase::Open {
            return Ok(false);
        }
        if matches!(
            step,
            Step::Refresh(_) | Step::RefreshCreated(_) | Step::Reread | Step::Reload
        ) && let Some(host) = &self.panes[side]
        {
            let base = host.search.owner.session.base_of(&host.path);
            crate::g2::plugins::custom_icons::refresh_folders(base, cx);
        }
        let leaves_virtual_listing = matches!(step, Step::OpenPlace(_))
            && self.panes[side].as_ref().is_some_and(|host| {
                host.recent.on || host.search.owner.active() || !host.nav.is_folder(&host.pane)
            });
        if let Some(result) = self
            .covered_step(side, &step, window, cx)
            .or_else(|| self.search_reread(side, &step))
        {
            return result;
        }
        if matches!(step, Step::Back | Step::MouseBack)
            && self.panes[side]
                .as_ref()
                .is_some_and(|host| host.search.owner.active())
        {
            self.search_update(side, None, |search, host| search.back(host), window, cx);
            return Ok(true);
        }
        // A refused or file row Enter keeps the search it was pressed in; only a folder it opens leaves it.
        let leaves = step != Step::OpenCursor
            || self.panes[side].as_ref().is_some_and(|host| {
                !host.pane.busy()
                    && host
                        .pane
                        .held
                        .row(host.pane.cursor)
                        .is_some_and(|row| row.dir)
            });
        if leaves {
            self.search_leave(side, window, cx);
        }
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return Ok(false);
        };
        host.prepare_grid_anchor();
        if host.stopped {
            return self.respawn_pane_backend(side, step, window, cx);
        }
        let failure = self.locale.catalog.tr("navigation.save_failed");
        let (nav, pane, selected) = (&mut host.nav, &mut host.pane, &mut host.selected);
        let result = match step {
            Step::Open(path) => nav.open(pane, &path),
            Step::OpenCursor => nav.open_cursor(pane).map(|file| file.is_none()),
            Step::OpenPlace(path) if leaves_virtual_listing => nav.open(pane, &path),
            Step::OpenPlace(path) => nav.open_place(pane, &path),
            Step::Back => nav.back(pane),
            Step::Forward => nav.forward(pane),
            Step::MouseBack => nav.mouse_back(pane),
            Step::Up => nav.parent(pane),
            Step::Refresh(select) => nav.refresh(pane, select),
            Step::RefreshCreated(target) => nav.refresh_created(pane, target),
            Step::Fresh => nav.fresh(pane),
            Step::Reread => Ok(nav.reread(pane, selected, false, false)),
            Step::Reload => nav.reload(pane, selected),
            Step::Retry => nav.retry(pane, selected),
            Step::SortColumn(key) => nav.sort_column(pane, &key, failure),
            Step::SortNext => nav.sort_next(pane, failure),
            Step::SortReverse => nav.sort_reverse(pane, failure),
            Step::ForgetSort => nav.forget_sort(pane, failure),
        };
        if let Err(refusal) = &result {
            host.status = self.locale.catalog.tr(refusal.key()).into();
            // A busy refusal also reaches the footer, where the listing's presses and keys say it.
            if *refusal == Refusal::Busy {
                let text = host.status.clone();
                self.status_note(&text, cx);
            }
        }
        self.run_navigation(side, window, cx);
        // The step closed a strip and then listed nothing, so nothing lands to send the mode that strip put off.
        self.settle_outline_mode(side, window, cx);
        cx.notify();
        result
    }

    // Producers that own the rows report here; a released gate pays the owed re-read and held sort.
    pub fn set_gate(
        &mut self,
        side: usize,
        gate: Gate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let failure = self.locale.catalog.tr("navigation.save_failed");
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        host.nav.gate = Gate {
            paths_pending: host.nav.gate.paths_pending,
            paths_orphans: host.nav.gate.paths_orphans,
            navigation_until: host.nav.gate.navigation_until,
            search: gate.search || host.search.owner.active(),
            ..gate
        };
        let _ = host.nav.apply_pending_sort(&mut host.pane, failure);
        let now = host.pane.now();
        host.nav.settle(&host.pane, now);
        self.run_navigation(side, window, cx);
        self.settle_size_order(side, window, cx);
        self.arm_watch(side, window, cx);
        self.columns_landed(side, window, cx);
        self.settle_settings(window, cx);
        self.settle_outline_mode(side, window, cx);
    }

    pub(crate) fn after_navigation(
        &mut self,
        side: usize,
        before: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        // The filter went with the folder it narrowed, so its strip goes too.
        if !host.filter.owner.up() && !host.jump.owner.up() && self.slots.strips[side].is_some() {
            self.jump_refresh(side, cx);
        }
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        Self::enter_filesystem(host, &mut self.surfaces[side].filesystem);
        if host.path != before && !host.pane.busy() {
            crate::g2::plugins::custom_icons::refresh_folders(&host.path, cx);
        }
        let landed = host.nav.landed;
        host.nav
            .after_reply(&mut host.pane, before, &mut host.selected);
        self.land_line(side, window);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let sorted = host.nav.committed_sort.take();
        // Nav.js applyPendingSelect only(index, true): the landed row is a lone mark, so v keeps it and a move carries it.
        if let Some((listing, row)) = host.nav.landed.filter(|now| landed != Some(*now))
            && listing == host.pane.held.listing
            && host.selected == [row]
        {
            host.input.selection.land_only(&mut host.selected, row);
        }
        host.take_lone_mark();
        if let Err(error) = super::outline::landed(host) {
            host.stopped = true;
            host.record_error(error, &self.locale);
        }
        // An order the folder took in another pane while this listing was out applies once it lands.
        let failure = self.locale.catalog.tr("navigation.save_failed");
        let _ = host.nav.apply_pending_sort(&mut host.pane, failure);
        if let Some(changed) = host.nav.reloaded.take() {
            let notice = crate::strips::status_host::reloaded(&self.locale.catalog, changed);
            self.status_messages(cx, |messages, now| {
                messages.say(
                    &notice,
                    false,
                    "",
                    flea::ui_logic_status_feedback::status::Hint::None,
                    now,
                )
            });
        }
        if let Some(order) = sorted {
            self.remember_global_sort(side, order);
        }
        self.tab_landed(side, window, cx);
        self.run_navigation(side, window, cx);
        self.settle_size_order(side, window, cx);
        self.finish_jump(side, cx);
        self.replay_queued(side, window, cx);
        self.arm_watch(side, window, cx);
        if self.panes[side]
            .as_ref()
            .is_some_and(|host| host.path != before && !host.pane.busy())
        {
            self.remember_dual();
        }
        if side == self.focus_side {
            self.settings_folder_arrived(window, cx);
        }
        self.columns_landed(side, window, cx);
        self.settle_settings(window, cx);
        self.settle_swap(window, cx);
        self.settle_outline_mode(side, window, cx);
        self.flush_pending_ipc(false, window, cx);
    }

    // PaneSwap.qml: a completed user sort becomes the window's fallback while folder memory is off.
    pub(super) fn remember_global_sort(
        &mut self,
        side: usize,
        order: crate::navigation::folder_state::Order,
    ) {
        if self.view == super::startup::View::Dual {
            return;
        }
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let mut folders = host.nav.folders.borrow_mut();
        if host.pane.state.search || folders.remember_sort || folders.global == order {
            return;
        }
        let patch = format!(
            "{{\"sort\":{{\"key\":\"{}\",\"reverse\":{}}}}}",
            crate::navigation::folder_state::stored_key(order.key),
            order.desc
        );
        let Ok(data) = flea::uistate::patched(
            &self.launch.settings.data,
            &flea::jsondoc::parse(&patch).unwrap(),
        ) else {
            return;
        };
        folders.global = order;
        drop(folders);
        self.launch.settings.data = data;
        host.nav
            .persist(patch, self.locale.catalog.tr("navigation.save_failed"));
    }

    /// PaneStates' PointHandler: a held press owns the rows, so a watched re-read waits for its release.
    pub(crate) fn hold_pointer(
        &mut self,
        side: usize,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get(side).and_then(Option::as_ref) else {
            return;
        };
        if host.nav.gate.pointer_held != held {
            let gate = Gate {
                pointer_held: held,
                ..host.nav.gate
            };
            self.set_gate(side, gate, window, cx);
        }
    }

    // A lost release cancels gesture state before allowing a watched listing to replace its rows.
    pub(crate) fn cancel_pointer(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side]
            .as_mut()
            .filter(|host| host.nav.gate.pointer_held)
        else {
            return;
        };
        host.input.cancel(&mut host.selected, &mut host.pane.cursor);
        host.input.press = None;
        host.input.pulled = None;
        // Each Columns track holds its own thumb; a Grid's is the pane input's, cancelled above.
        for track in host.columns.iter_mut().flat_map(|c| &mut c.scroll) {
            track.input.grab = None;
        }
        self.hold_pointer(side, false, window, cx);
        cx.notify();
    }

    pub(crate) fn arm_watch(&mut self, side: usize, window: &Window, cx: &mut Context<Self>) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        let Some(due) = host.nav.watch.due else {
            host.watch_task = None;
            return;
        };
        if host
            .watch_task
            .as_ref()
            .is_some_and(|(armed, _)| *armed == due)
        {
            return;
        }
        let wait = due.saturating_sub(host.pane.now());
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait))
                .await;
            let _ = cx.update(|window, cx| {
                this.update(cx, |shell, cx| shell.watch_due(side, window, cx))
            });
        });
        host.watch_task = Some((due, task));
    }

    pub(crate) fn window_returned(&mut self, window: &Window, cx: &mut Context<Self>) {
        for side in 0..self.panes.len() {
            let Some(host) = self.panes[side].as_mut() else {
                continue;
            };
            let fs = self.surfaces[side]
                .filesystem
                .facts
                .as_ref()
                .filter(|facts| facts.path == host.path)
                .map_or("", |facts| facts.name.as_str());
            if !crate::navigation::watch::blind(fs, host.sizes.class().unwrap_or_default()) {
                continue;
            }
            let now = host.pane.now();
            let path = host.pane.path().to_owned();
            host.nav.changed(&host.pane, &path, now);
            self.arm_watch(side, window, cx);
        }
    }

    fn watch_due(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        host.watch_task = None;
        if !window.is_visible() && !self.agent.has_pending_waits() && host.nav.watch.rest_unseen() {
            return;
        }
        host.prepare_grid_anchor();
        let now = host.pane.now();
        if host.nav.fire_watch(&mut host.pane, &host.selected, now) {
            self.run_navigation(side, window, cx);
        }
        self.arm_watch(side, window, cx);
    }

    /// The window is seen again, or something outside reads it unseen: a re-read left resting goes out.
    pub(crate) fn watch_seen(&mut self, wanted: bool, window: &Window, cx: &mut Context<Self>) {
        for side in 0..self.panes.len() {
            if let Some(host) = self.panes[side].as_mut() {
                host.nav.watch.seen(host.pane.now(), wanted);
            }
            self.arm_watch(side, window, cx);
        }
    }
}

#[cfg(test)]
#[path = "navigate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "navigate_sort_tests.rs"]
mod sort_tests;
