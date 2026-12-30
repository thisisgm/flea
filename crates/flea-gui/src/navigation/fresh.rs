//! An operation result takes ownership of its folder's unfinished reread.
use super::{Command, Navigator, Refusal};
use crate::pane::{swap::Options, Pane};

impl Navigator {
    /// A re-read this window asks for itself; one already out answers it too.
    pub fn reread(
        &mut self,
        pane: &mut Pane,
        selected: &[usize],
        want_changed: bool,
        select: bool,
    ) -> bool {
        pane.swap.own();
        self.read_again(pane, selected, (want_changed, select), false)
    }

    pub fn fresh(&mut self, pane: &mut Pane) -> Result<bool, Refusal> {
        self.drop_select();
        self.discard_anchor();
        let path = pane.path().to_owned();
        if let Some(pending) = pane
            .swap
            .pending
            .as_mut()
            .filter(|pending| pending.path == path && !pending.options.search)
        {
            pending.options.in_place = false;
            pending.options.restore_name = None;
            pending.retained_cursor = None;
            self.restore = None;
            if !pending.options.start_at_top {
                pending.options.start_at_top = true;
                pending.parked_until = None;
                pending.following = pending.following.take().filter(|held| held.start == 0);
                pending.retained_start = pending
                    .ready
                    .as_ref()
                    .filter(|held| held.start != 0 && pending.following.is_none())
                    .map(|_| 0);
                let top = pending.retained_start;
                pane.retire_anchor();
                if let Some(request) = top.and_then(|start| pane.anchor_window(start)) {
                    self.emit(Command::Window {
                        start: request.start,
                        count: request.count,
                    });
                }
            }
        }
        let options = Options {
            kept_query: pane.state.query.clone(),
            supersede: true,
            ..Options::default()
        };
        self.open_without_history(pane, &path, options, None, false)
    }

    /// Asks the listing still out again with what it owes unchanged, dropping any answer it already took.
    pub(crate) fn ask_again(&mut self, pane: &mut Pane) {
        let Some(pending) = pane.swap.pending.as_mut() else {
            return;
        };
        pending.total = None;
        pending.folder = Default::default();
        pending.ready = None;
        pending.following = None;
        pending.parked_until = None;
        pending.retained_start = None;
        pending.retained_cursor = None;
        let path = pending.path.clone();
        pane.requests.cancel();
        if let Some(restore) = self.restore.as_mut() {
            restore.locate = None;
            restore.total = 0;
            restore.fetched = false;
        }
        // A retained landing had moved the anchor to its row in the numbering dropped here.
        if let Some(anchor) = self.anchor.as_mut().filter(|anchor| anchor.path == path) {
            anchor.index = pane.cursor;
        }
        let reload = self
            .reload_from
            .as_ref()
            .is_some_and(|(folder, _)| *folder == path);
        let mut listing = self.listing(pane, &path, reload);
        listing.request = (path == "/").then_some(pane.list_requests);
        self.emit(Command::List(listing));
    }
}
