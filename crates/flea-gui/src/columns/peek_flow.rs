use super::peeks::{Landed, Peeked};
use super::*;

impl Area {
    /// ask(): again re-asks a held column, rearm asks with the first ask out, because the backend unwatched it.
    pub fn ask(&mut self, lens: &Lens<'_>, path: &str, again: bool, rearm: bool) {
        let ask = lens.ask(path, &self.drawn);
        if self.peeks.should_ask(&ask, again, rearm) {
            self.peeks.pending.track(path, &ask.sent());
            let child =
                std::path::Path::new(path).parent() == Some(std::path::Path::new(lens.here));
            let line = if self.folder_mtimes {
                ask.line_with_folder_mtime(child, true)
            } else {
                ask.line(child)
            };
            self.outbox.push(line);
            self.peek_requests += 1;
        }
    }

    /// onPeeked: a reply this view asked for under the folder's current order lands, the rest drop.
    pub fn peeked(
        &mut self,
        reply: &Peeked,
        pane: &PaneView<'_>,
        ports: &mut Ports<'_>,
        now: u64,
    ) -> Landed {
        let lens = pane.lens;
        let child = pane.child();
        let cursor_is_dir = pane.cursor_row.is_some_and(|row| row.dir);
        let (landed, changed) = self.peeks.land(reply, &lens.tag(&reply.path));
        if changed && self.draws(&reply.path) {
            self.ask(&lens, &reply.path, true, false);
        }
        if landed != Landed::Stored {
            return landed;
        }
        let settles = geometry::should_settle_hero(
            cursor_is_dir,
            &reply.path,
            &child,
            reply.denied.is_some(),
            reply.rows.len(),
        );
        if settles {
            self.hero_settled = Some(reply.path.clone());
        }
        self.landing.answered(&reply.path);
        if self.defer_cursor {
            self.rebuild(pane);
            return landed;
        }
        let answered = self.answered(&lens, &child);
        self.host
            .peek_landed(Self::cursor(pane, &child), answered, ports.swap);
        self.sync(pane, ports, now);
        landed
    }

    /// A change during a scan is owed once the outstanding scan for that column has answered.
    pub fn changed(&mut self, path: &str, lens: &Lens<'_>) {
        if self.draws(path) && !self.peeks.pending.mark_changed(path) && self.answered(lens, path) {
            self.ask(lens, path, true, false);
        }
    }

    pub(crate) fn peek_superseded(&mut self, reply: &Peeked, pane: &PaneView<'_>) {
        if self.peeks.pending.drop_one(&reply.sent())
            && self.draws(&reply.path)
            && pane.child() == reply.path
        {
            self.ask(&pane.lens, &reply.path, true, false);
        }
    }

    fn draws(&self, path: &str) -> bool {
        self.visible && self.drawn.iter().any(|drawn| drawn == path)
    }

    /// A folder's remembered order changed with the path unchanged: each drawn column held under another order asks again.
    pub fn orders_changed(&mut self, lens: &Lens<'_>) {
        if self.visible {
            for path in self.drawn.clone() {
                self.ask(lens, &path, false, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_direct_child_is_replaceable_on_the_wire() {
        let mut area = Area::new(1100., 700., None, 0.33, PreviewSettings::default());
        let lens = Lens {
            here: "/files/open",
            hidden: false,
            hidden_last: false,
            first: 4,
            orders: &|_| None,
        };
        area.ask(&lens, "/files", false, false);
        area.ask(&lens, "/files/open/child", false, false);
        assert_eq!(area.outbox.len(), 2);
        for (line, (path, child)) in area
            .outbox
            .iter()
            .zip([("/files", false), ("/files/open/child", true)])
        {
            let doc = flea::jsondoc::parse(line).unwrap();
            assert_eq!(
                doc.get("c").and_then(flea::jsondoc::Json::as_str),
                Some("peek")
            );
            assert_eq!(
                doc.get("path").and_then(flea::jsondoc::Json::as_str),
                Some(path)
            );
            assert_eq!(
                doc.get("child").and_then(flea::jsondoc::Json::as_bool),
                Some(child)
            );
        }
    }
}
