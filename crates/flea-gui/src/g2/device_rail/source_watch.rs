//! Drive the rail from watch wakes while its source is active.
use super::Source;
use crate::g2::device_rail::watch::{DeviceWatch, WakeKind, WatchEvent};
#[cfg(test)]
use async_channel::Receiver;
use gpui::Context;

#[derive(Default)]
pub(super) enum WatchMode {
    #[default]
    Kernel,
    #[cfg(test)]
    Manual(Option<Receiver<WatchEvent>>),
}

impl WatchMode {
    pub(super) fn default_mode() -> Self {
        #[cfg(not(test))]
        return Self::default();
        #[cfg(test)]
        return Self::Manual(None);
    }
}

pub(super) enum ActiveWatch {
    Kernel {
        _watch: DeviceWatch,
    },
    #[cfg(test)]
    Manual,
}

impl Source {
    #[cfg(test)]
    pub(crate) fn with_watch_wakes(mut self, wakes: Receiver<WatchEvent>) -> Self {
        self.watch_mode = WatchMode::Manual(Some(wakes));
        self
    }

    pub(super) fn sync_watch(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            self.watch_task = None;
            self.watch = None;
            self.set_event_driven(false);
            return;
        }
        if self.watch.is_some() {
            return;
        }

        let events = match &mut self.watch_mode {
            WatchMode::Kernel => {
                let (handle, events) = DeviceWatch::start();
                self.watch = Some(ActiveWatch::Kernel { _watch: handle });
                Some(events)
            }
            #[cfg(test)]
            WatchMode::Manual(events) => {
                self.watch = Some(ActiveWatch::Manual);
                events.take()
            }
        };
        // Kernel waits for WatchEvent::Armed or KernelOnly; only the test default Manual(None) starts armed.
        self.set_event_driven(events.is_none());

        self.watch_task = events.map(|events| {
            cx.spawn(async move |this, cx| {
                while let Ok(event) = events.recv().await {
                    if this
                        .update(cx, |source, cx| match event {
                            WatchEvent::Armed => source.on_watch_armed(true, cx),
                            WatchEvent::KernelOnly => source.on_watch_armed(false, cx),
                            WatchEvent::Wake(kind) => source.on_watch_wake(kind, cx),
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = this.update(cx, |source, cx| {
                    if source.active {
                        source.watch = None;
                        source.set_event_driven(false);
                        source.advance(cx);
                    }
                });
            })
        });
    }

    fn set_event_driven(&mut self, armed: bool) {
        self.devices.event_driven = armed;
        self.listing.event_driven = armed;
    }

    fn on_watch_armed(&mut self, dirs_watched: bool, cx: &mut Context<Self>) {
        let was_kernel_armed = self.devices.event_driven;
        self.devices.event_driven = true;
        self.listing.event_driven = dirs_watched;
        let now = self.now(cx);
        if !was_kernel_armed {
            // Refresh once after arming to cover changes since the fallback probes started; drives only if one changed since the launch listed them.
            if let Some(witness) = self.witness.take() {
                let check = cx
                    .background_executor()
                    .spawn(async move { witness.holds() });
                self.readers.push(cx.spawn(async move |this, cx| {
                    if !check.await {
                        let _ = this.update(cx, |source, cx| {
                            if source.active {
                                let now = source.now(cx);
                                let effects = source.devices.poll(now);
                                source.apply(effects, cx);
                            }
                        });
                    }
                }));
            } else {
                let effects = self.devices.poll(now);
                self.apply(effects, cx);
            }
            let effects = self.listing.poll(now);
            self.listing_effects(effects, cx);
        } else if dirs_watched {
            let effects = self.listing.poll(now);
            self.listing_effects(effects, cx);
        }
        self.arm(cx);
    }

    pub(crate) fn on_watch_wake(&mut self, kind: WakeKind, cx: &mut Context<Self>) {
        if !self.active || kind.is_empty() {
            return;
        }
        let now = self.now(cx);
        if kind.devices() {
            let effects = self.devices.poll(now);
            self.apply(effects, cx);
        }
        if kind.mounts() {
            let effects = self.listing.poll(now);
            self.listing_effects(effects, cx);
        }
        if kind.devices() {
            // The immediate refresh can precede MTP registration.
            self.listing.follow_device_wake(now);
        }
        self.publish(cx);
        self.arm(cx);
    }

    pub(crate) fn on_window_activated(&mut self, cx: &mut Context<Self>) {
        if self.active {
            // A missing or parked lsblk is asked again here, so installing or repairing it later still recovers.
            if std::mem::take(&mut self.devices.missing) || self.devices.parked {
                let effects = self.devices.poll(self.now(cx));
                self.apply(effects, cx);
            }
            let effects = self.listing.refresh_on_activation(self.now(cx));
            self.listing_effects(effects, cx);
            self.arm(cx);
        }
    }
}
