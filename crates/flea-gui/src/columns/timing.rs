use super::*;

impl Area {
    /// One timer serves the landing's cap and minimum and the folder fallback.
    pub fn tick(&mut self, pane: &PaneView<'_>, ports: &mut Ports<'_>, now: u64) {
        self.landing.tick(now);
        if self.defer_cursor {
            self.rebuild(pane);
            return;
        }
        let child = pane.child();
        let answered = self.answered(&pane.lens, &child);
        self.host
            .fall_back(Self::cursor(pane, &child), answered, ports.swap, now);
        self.sync(pane, ports, now);
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.landing
            .next_deadline()
            .into_iter()
            .chain(self.host.fallback_at.filter(|_| !self.defer_cursor))
            .chain(self.settle_later.filter(|_| !self.defer_cursor))
            .min()
    }
}
