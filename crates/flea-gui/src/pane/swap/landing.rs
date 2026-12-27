//! The pane side of a listing swap: where a landing puts the cursor and how a search session reply opens its pair.
use super::{Generation, Options, Pending};

impl super::super::Pane {
    // A live search re-answer keeps the cursor's file, as PaneSwap.qml does; any other landing starts at the window.
    pub(crate) fn landing_cursor(
        &self,
        pending: &Pending,
        held: &crate::list::pane::Held,
    ) -> usize {
        if pending.options.in_place {
            return pending
                .options
                .restore_name
                .as_ref()
                .and_then(|name| held.rows.iter().position(|row| &row.name == name))
                .map(|at| held.index_at(at))
                .unwrap_or(self.cursor)
                .min(held.total.saturating_sub(1));
        }
        let reanswer = pending.options.search
            && self.state.search
            && self.path() == pending.path
            && self.state.query == pending.options.kept_query;
        let kept = reanswer.then(|| self.held.row(self.cursor)).flatten();
        if pending.options.contents_refresh {
            return kept
                .and_then(|old| held.rows.iter().position(|row| row.name == old.name))
                .map_or(self.cursor, |at| held.index_at(at))
                .min(held.total.saturating_sub(1));
        }
        flea::ui_logic_file_search::Session::kept_index(
            kept.map(|row| row.name.as_str()),
            held.rows.iter().map(|row| row.name.as_str()),
            held.start,
        )
    }

    #[cfg(test)]
    pub fn receive_session(
        &mut self,
        reply: flea::protocol::Reply,
        generation: Generation,
        now: u64,
    ) -> Result<bool, String> {
        self.receive_session_window(reply, generation, None, now)
    }

    pub(crate) fn receive_session_window(
        &mut self,
        reply: flea::protocol::Reply,
        generation: Generation,
        count: Option<usize>,
        now: u64,
    ) -> Result<bool, String> {
        if self.swap.session.drops(generation) {
            return Ok(false);
        }
        if generation == Generation::ZERO {
            return self.receive_at(reply, now);
        }
        if let flea::protocol::Reply::Listed { path, total } = &reply {
            if self.busy() {
                return Ok(false);
            }
            if count.is_some_and(|count| count > flea::ui_logic_file_search::CONTENTS_MAX_WINDOW) {
                return Err("pane.reply_window".into());
            }
            // The refreshed pair replaces every request against the old numbering, including sparse windows.
            if count.is_some() {
                self.requests.cancel();
            }
            self.swap.unheld_total = None;
            self.swap.unheld_ready = None;
            self.swap.pending = Some(Pending {
                path: path.clone(),
                total: Some(*total),
                folder: Default::default(),
                first: count.unwrap_or_else(|| {
                    self.swap
                        .search_first
                        .filter(|(sent, _)| *sent == generation)
                        .map_or_else(|| self.first_count(), |(_, first)| first)
                }),
                ready: None,
                following: None,
                parked_until: None,
                retained_start: None,
                retained_cursor: None,
                options: Options {
                    search: true,
                    contents_refresh: count.is_some(),
                    kept_query: self.swap.session.query.clone(),
                    ..Options::default()
                },
            });
            return Ok(false);
        }
        self.receive_at(reply, now)
    }
}
