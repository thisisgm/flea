//! Drive the rail from watch wakes while its source is active.
use super::Source;
use crate::g2::device_rail::watch::{DeviceWatch, WakeKind};
#[cfg(test)]
use async_channel::Receiver;
use gpui::Context;

#[derive(Default)]
pub(super) enum WatchMode {
    #[default]
    Kernel,
    #[cfg(test)]
    Manual(Option<Receiver<WakeKind>>),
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
    pub(crate) fn with_watch_wakes(mut self, wakes: Receiver<WakeKind>) -> Self {
        self.watch_mode = WatchMode::Manual(Some(wakes));
        self
    }

    pub(super) fn sync_watch(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            self.watch_task = None;
            self.watch = None;
            return;
        }
        if self.watch.is_some() {
            return;
        }

        let (armed, wakes) = match &mut self.watch_mode {
            WatchMode::Kernel => {
                let (handle, wakes) = DeviceWatch::start();
                let armed = handle.armed();
                self.watch = Some(ActiveWatch::Kernel { _watch: handle });
                (armed, armed.then_some(wakes))
            }
            #[cfg(test)]
            WatchMode::Manual(wakes) => {
                self.watch = Some(ActiveWatch::Manual);
                (true, wakes.take())
            }
        };
        self.devices.event_driven = armed;
        self.listing.event_driven = armed;

        self.watch_task = wakes.map(|wakes| {
            cx.spawn(async move |this, cx| {
                while let Ok(kind) = wakes.recv().await {
                    if this
                        .update(cx, |source, cx| source.on_watch_wake(kind, cx))
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = this.update(cx, |source, cx| {
                    if source.active {
                        source.watch = None;
                        source.devices.event_driven = false;
                        source.listing.event_driven = false;
                        source.advance(cx);
                    }
                });
            })
        });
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
            // The immediate udev refresh can precede MTP registration.
            let effects = if kind.devices() {
                self.listing.poll(now)
            } else {
                self.listing.refresh_mounts(now)
            };
            self.listing_effects(effects, cx);
        }
        if kind.devices() {
            self.listing.follow_device_wake(now);
        }
        self.publish(cx);
        self.arm(cx);
    }

    pub(crate) fn on_window_activated(&mut self, cx: &mut Context<Self>) {
        if self.active {
            let effects = self.listing.refresh_on_activation(self.now(cx));
            self.listing_effects(effects, cx);
            self.arm(cx);
        }
    }
}
