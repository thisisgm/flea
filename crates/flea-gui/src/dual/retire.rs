//! The right pane outlives Dual by a short grace, then its backend, rows, watches and timers go back.
use super::swap::Swap;
use crate::{
    backend::Event,
    g2::file_clipboard::carry::Carrying,
    navigation::{anchor::Anchor, folder_state::Order, history::History, Listing},
    pane::Kind,
    state::Shell,
    window::{lifecycle::Phase, pane::PaneHost, startup::View},
};
use gpui::{AnyWindowHandle, Context, Subscription, Task, Window};
use std::time::Duration;

/// How long a hidden right pane stays warm, so a quick look at another view costs no restart.
pub(crate) const GRACE: Duration = Duration::from_secs(3);

/// The hidden right pane's end: the grace running, or the work it waits on, and what a later pane takes up again.
#[derive(Default)]
pub struct Retire {
    grace: Option<Task<()>>,
    waiting: Option<Subscription>,
    rest: Option<Rest>,
}

impl Retire {
    /// Dual is back, or the window is going: the pane keeps its backend.
    pub(crate) fn cancel(&mut self) {
        self.grace = None;
        self.waiting = None;
    }

    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.grace.is_none() && self.waiting.is_none()
    }

    #[cfg(test)]
    pub(crate) fn waits_without_a_timer(&self) -> bool {
        self.grace.is_none() && self.waiting.is_some()
    }
}

/// What the right pane showed when it was let go; its folder rests in the launch paths.
pub(crate) struct Rest {
    /// Only an order the folder's own settings would not give again.
    order: Option<Order>,
    history: History,
    anchor: Option<Anchor>,
    list_requests: usize,
}

impl Rest {
    /// The order and the count go in before the listing is asked, which reads both.
    pub(crate) fn before_listing(&mut self, host: &mut PaneHost) {
        host.pane.list_requests = self.list_requests + 1;
        host.nav.history = std::mem::take(&mut self.history);
        if let Some(order) = self.order {
            host.nav.order = order;
            host.nav.preserve_sort = true;
        }
    }

    /// The cursor, marks and scroll land by name with the rows, as a re-read of the same folder lands them.
    pub(crate) fn after_listing(self, host: &mut PaneHost, listing: &mut Listing) {
        host.nav.preserve_sort = false;
        let Some(anchor) = self.anchor else {
            return;
        };
        listing.select = anchor.target();
        if anchor.lone {
            host.input.selection.only(&mut host.selected, anchor.index);
        }
        host.nav.anchor = Some(anchor);
    }
}

/// Search results, Recent and a filter are rows no folder listing gives back, so their pane stays until they are closed.
fn finding(host: &PaneHost) -> bool {
    host.recent.on
        || host.pane.state.search
        || host.search.owner.active()
        || !host.filter.owner.query().is_empty()
        || !host.jump.owner.query().is_empty()
}

fn rest(host: &mut PaneHost) -> (String, Rest) {
    let path = host.pane.place().to_owned();
    let shown =
        !host.pane.busy() && host.pane.state.kind == Kind::Ready && host.pane.path() == path;
    let anchor = if shown {
        let mut anchor = Anchor::capture(&host.pane, &host.selected, false, false);
        anchor.lone &= host.input.selection.is_lone();
        Some(anchor)
    } else {
        // Let go again before its rows came back, so what it was given still stands.
        host.nav.anchor.take().filter(|anchor| anchor.path == path)
    };
    let own = host.nav.folders.borrow().order_for(&path);
    let rest = Rest {
        order: Some(host.nav.order).filter(|order| *order != own),
        history: std::mem::take(&mut host.nav.history),
        anchor,
        list_requests: host.pane.list_requests,
    };
    (path, rest)
}

impl Shell {
    /// Dual was left: the right pane has one grace to be asked for again.
    pub(crate) fn dual_retire_arm(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.panes[1].is_some() && self.dual_focus.retire.waiting.is_none() {
            self.dual_retire_after(window.window_handle(), cx);
        }
    }

    fn dual_retire_after(&mut self, handle: AnyWindowHandle, cx: &mut Context<Self>) {
        if self.dual_focus.retire.grace.is_some() {
            return;
        }
        self.dual_focus.retire.grace = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(GRACE).await;
            let _ = handle.update(cx, |_, window, cx| {
                this.update(cx, |shell, cx| shell.dual_retire_due(window, cx))
            });
        }));
    }

    fn dual_retire_due(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dual_focus.retire.cancel();
        if self.view == View::Dual
            || self.dual_pending
            || self.lifecycle.phase() != Phase::Open
            || self.panes[1].is_none()
        {
            return;
        }
        if !self.right_pane_working(window.window_handle(), cx) {
            self.retire_right_pane(window, cx);
            return;
        }
        // Every reply and every closed card notifies the window, so waiting on work needs no timer.
        let handle = window.window_handle();
        // A carry can also land in another window, which only its global tells.
        self.dual_focus.retire.waiting = Some(Subscription::join(
            cx.observe_self(move |shell, cx| shell.dual_retire_recheck(handle, cx)),
            cx.observe_global::<Carrying>(move |shell, cx| shell.dual_retire_recheck(handle, cx)),
        ));
    }

    fn dual_retire_recheck(&mut self, handle: AnyWindowHandle, cx: &mut Context<Self>) {
        if self.dual_focus.retire.waiting.is_some() && !self.right_pane_working(handle, cx) {
            self.dual_focus.retire.waiting = None;
            self.dual_retire_after(handle, cx);
        }
    }

    /// Work that would be lost or orphaned with the right pane: a swap still moving, which may put both folders back, a write or a transfer out, a merge only it can undo, results it shows, or a card or question it answers.
    fn right_pane_working(&self, handle: AnyWindowHandle, cx: &gpui::App) -> bool {
        let Some(host) = &self.panes[1] else {
            return false;
        };
        let backend = host.backend.as_ref();
        // A plugin place lists through this window's plugin service, which a fresh pane does not start on.
        let place = host.pane.place().starts_with("plugin://");
        // Rows lifted here ride until they land, and the pane they came from ending would drop them.
        let carrying = cx.try_global::<Carrying>();
        let carried =
            carrying.is_some_and(|carrying| carrying.lifted_from(handle.window_id().as_u64(), 1));
        // A mark outside the held rows has no name to find it by later, so the marks stay where they are.
        let unnamed = || {
            let mut marks = host.selected.iter();
            marks.any(|&row| host.pane.held.row(row).is_none())
        };
        let swapping = self.dual_focus.swap.as_ref().is_some_and(Swap::moving);
        swapping
            || backend.is_some_and(|backend| backend.working() || backend.holds_merge_undo())
            || place
            || finding(host)
            || unnamed()
            || carried
            || self.right_pane_operating(cx)
            || self.right_pane_asking(cx)
    }

    fn right_pane_operating(&self, cx: &gpui::App) -> bool {
        let overlay = self.operation_view(1).is_some_and(|view| {
            let overlay = view.read(cx);
            let model = &overlay.model;
            overlay.modal(cx)
                || model.jobs.visible()
                || model.wire.transfer.running
                || !model.wire.queued.is_empty()
                || !model.wire.held.is_empty()
                || model.emptying.running
                || model.confirm.is_some()
                || model.trash_held.is_some()
                || model.menu_held.is_some()
                || model.external_delete.is_some()
                || !model.outbox.is_empty()
        });
        let archive = &self.operations.archive;
        let flash = archive.flash.running()
            || archive.flash.pending()
            || archive.flash.shown()
            || archive.picking.is_some();
        let trash = self.trash.as_ref().is_some_and(|trash| {
            let view = &trash.pane.read(cx).host.view;
            trash.backend_side == 1 && (view.opened || view.operation_active)
        });
        overlay
            || trash
            || (archive.flash_side == 1 && flash)
            || (archive.card_side == 1 && archive.card_open())
            || self.operations.fileops.deleting[1].is_some()
            || self.clipboard.captured[1].is_some()
            || self.clipboard.board.paths_pending(1)
    }

    fn right_pane_asking(&self, cx: &gpui::App) -> bool {
        let output = self.output.view.as_ref();
        let output = output.is_some_and(|view| view.read(cx).model.busy) || self.output_showing(cx);
        let captured = self.menu.captured.as_ref();
        (self.output.owner == 1 && output)
            || (self.permissions.owner == 1 && self.permissions_showing(cx))
            || captured.is_some_and(|captured| captured.side == 1)
            || self.menu.launching.iter().any(|(side, _)| *side == 1)
            || self.rename.edit.as_ref().is_some_and(|edit| edit.side == 1)
            || self.rename.bulk.as_ref().is_some_and(|bulk| bulk.side == 1)
            || self.rename.paths == Some(1)
            || self.rename.sent[1]
            || self.properties.as_ref().is_some_and(|open| open.side == 1)
            || self.run_card.as_ref().is_some_and(|open| open.side == 1)
            || self.open_with.as_ref().is_some_and(|open| open.side == 1)
            || self.open_with_launch[1].is_some()
            || self.opener[1].waiting()
            || self.quick_look.as_ref().is_some_and(|look| look.side == 1)
    }

    fn retire_right_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.panes[1].as_mut() else {
            return;
        };
        let (path, rest) = rest(host);
        if let Some(preview) = &host.preview {
            preview.update(cx, |preview, cx| preview.hide(window, cx));
        }
        host.list.borrow().pictures.release(window, cx);
        if let Some(backend) = &host.backend {
            backend.quit();
        }
        // Drop the idle operations view and reassign closed Trash before drain so normal retirement emits no false errors.
        self.operations.observers[1] = None;
        self.operations.views[1] = None;
        self.operations.sticky[1].clear();
        self.operations.origins[1] = None;
        if let Some(trash) = self.trash.as_mut().filter(|trash| trash.backend_side == 1) {
            trash.backend_side = 0;
        }
        // Every owner drops what it keeps for a backend on that backend's drain, which nothing here waits for.
        self.receive(1, Event::Drained, window, cx);
        self.panes[1] = None;
        self.surfaces[1] = Default::default();
        self.deadlines[1] = None;
        self.strip.landing_request[1] = None;
        self.lifecycle.retire(1);
        self.launch.paths[1] = path;
        self.launch.select[1] = None;
        self.dual_focus.retire.rest = Some(rest);
        crate::heap_trim::schedule_give_back(cx.background_executor());
    }

    /// What `side` rests on, for the one pane that takes it up.
    pub(crate) fn take_rest(&mut self, side: usize) -> Option<Rest> {
        (side == 1)
            .then(|| self.dual_focus.retire.rest.take())
            .flatten()
    }
}
