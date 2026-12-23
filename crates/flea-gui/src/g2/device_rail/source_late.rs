//! The launch's lsblk answer, taken when the rail mounts or, when it is still running then, as soon as it lands.
use super::*;

impl Source {
    /// The launch's own lsblk answer, so DEVICES draws in the window's first frame (SW-07); the poll still lists.
    pub fn seed(&mut self, listing: String) {
        let _ = self
            .devices
            .list_exited(&crate::g2::device_rail::process::Outcome {
                stdout: listing,
                ..Default::default()
            });
    }

    /// Keeps a launch probe the mount found unanswered; the rail's own listing races it, and the first answer wins.
    pub(crate) fn follow_late(&mut self, probe: seed::ReadyProbe, cx: &mut Context<Self>) {
        if !self.active || self.devices.first_answered {
            return;
        }
        let answer = probe.answer();
        self.late = Some(probe);
        self.readers.push(cx.spawn(async move |this, cx| {
            if let Ok(seed) = answer.recv().await {
                let _ = this.update(cx, |source, cx| source.late_answered(seed, cx));
            }
        }));
    }

    /// The last look before the first draw; true when the launch probe answered since the mount.
    pub(crate) fn take_late(&mut self, cx: &mut Context<Self>) -> bool {
        let answer = self.late.as_ref().map(seed::ReadyProbe::answer);
        let Some(seed) = answer.and_then(|answer| answer.try_recv().ok()) else {
            return false;
        };
        self.late_answered(seed, cx);
        true
    }

    fn late_answered(&mut self, seed: seed::Seed, cx: &mut Context<Self>) {
        self.late = None;
        if self.devices.first_answered {
            return;
        }
        if !self.hostname_ready {
            self.devices.hostname = hostname_of(&seed.hostname);
            self.hostname_ready = true;
        }
        let effects = self.devices.answer_early(seed.listing);
        self.apply(effects, cx);
    }
}
