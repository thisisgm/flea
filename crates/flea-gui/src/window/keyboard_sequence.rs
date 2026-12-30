use super::{Keyboard, Seat};

#[derive(Clone, Debug)]
pub(super) struct SequenceRow {
    pane: u64,
    moves: usize,
    row: Option<(String, Option<String>)>,
}

impl Keyboard {
    pub(crate) fn capture_sequence_path(&mut self, path: &str) {
        self.sequence_path.clear();
        self.sequence_path.push_str(path);
    }

    pub(crate) fn capture_sequence_row(&mut self, pane: &crate::list::pane::Pane) {
        self.capture_sequence_path(pane.path());
        self.sequence_row = Some(SequenceRow {
            pane: pane.identity(),
            moves: pane.moves,
            row: pane
                .held
                .row(pane.cursor)
                .map(|row| (row.name.clone(), row.source.clone())),
        });
    }

    pub(crate) fn refresh_sequence_row(
        &mut self,
        pane: &crate::list::pane::Pane,
        seat: Seat,
    ) -> bool {
        let Some(armed) = &self.sequence_row else {
            return false;
        };
        let same_scope = armed.pane == pane.identity()
            && armed.moves == pane.moves
            && self.sequence_path == pane.path();
        let same_file = same_scope
            && armed.row.as_ref().is_some_and(|(name, source)| {
                pane.held.row(pane.cursor).is_some_and(|row| {
                    &row.name == name
                        && match (source, &row.source) {
                            (Some(before), Some(after)) => before == after,
                            _ => true,
                        }
                })
            });
        if let Some((_, previous)) = self.sequence.pending() {
            let renumbered = previous.listing != seat.listing;
            if !same_scope || (renumbered && !same_file) {
                self.disarm();
            } else if renumbered {
                self.sequence.refresh_seat(seat);
            }
        } else if !same_file {
            self.sequence_row = None;
        }
        same_file
    }

    pub(crate) fn sequence_path(&self) -> &str {
        &self.sequence_path
    }
}

impl crate::state::Shell {
    pub(crate) fn sync_sequence_after_listing(&mut self, side: usize) {
        if side != self.focus_side || self.keyboard.sequence_row.is_none() {
            return;
        }
        let Some(host) = &self.panes[side] else {
            return;
        };
        if host.pane.busy()
            || host.nav.pending_select.is_some()
            || (host.pane.held.total > 0 && host.pane.held.row(host.pane.cursor).is_none())
        {
            return;
        }
        let seat = Seat {
            listing: host.pane.held.listing as u64,
            cursor: host.pane.cursor,
            view: self.view as u64,
            focus: self.focus_side as u64,
            ..Default::default()
        };
        let same_file = self.keyboard.refresh_sequence_row(&host.pane, seat);
        self.operations.fileops.refresh_arm(seat, same_file);
    }
}
