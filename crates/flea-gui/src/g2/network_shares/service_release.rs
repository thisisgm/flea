//! A release uses its row identity once and keeps the completed result after the worker ends.
use super::*;

/// gio and fusermount ask for no password here, so a share that has not answered by then is hung.
pub const UNMOUNT_WAIT_MS: u64 = 15_000;

/// The unmount in flight: when it is given up, and whose it is.
pub(super) struct Releasing {
    pub(super) due: u64,
    label: String,
    origin: u64,
}

impl Service {
    pub fn unmount(
        &mut self,
        entry: &flea::ui_logic_device_rail::RailEntry,
        listing: &str,
        origin: u64,
        cx: &mut Context<Self>,
    ) {
        if let Some(running) = &self.releasing {
            cx.emit(ServiceEvent(Effect::Say {
                note: Note::new("device.still_unmounting", &[&running.label]),
                origin,
            }));
            return;
        }
        let Some(job) = super::super::menus::unmount(entry, listing) else {
            return;
        };
        let now = self.now(cx);
        let effects = self.mounts.retire_location(&entry.uri);
        self.apply(effects, now, cx);
        let label = entry.label.clone();
        let handle = self.runner.start(job);
        let events = handle.events.clone();
        let run = self.release.start(handle);
        self.releasing = Some(Releasing {
            due: now + UNMOUNT_WAIT_MS,
            label: label.clone(),
            origin,
        });
        self.readers.retain(|reader| !reader.is_ready());
        self.readers.push(cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if let Event::Exited(out) = event {
                    let _ = this.update(cx, |this, cx| {
                        if !this.release.ended(run) {
                            return;
                        }
                        this.releasing = None;
                        this.result = if out.code == 0 {
                            super::super::result::ResultState::Unmounted
                        } else {
                            super::super::result::ResultState::Failed
                        };
                        cx.emit(ServiceEvent(Effect::RefreshMounts));
                        let note = if out.code == 0 {
                            Note::new("network.unmounted", &[&label])
                        } else {
                            Note::new("network.unmount_failed", &[])
                        };
                        cx.emit(ServiceEvent(Effect::Say { note, origin }));
                    });
                    break;
                }
            }
        }));
        self.arm(now, cx);
    }

    /// A share whose server stopped answering frees the slot, so the next unmount can run.
    pub(super) fn release_expired(&mut self, now: u64, cx: &mut Context<Self>) {
        let Some(hung) = self.releasing.take_if(|running| now >= running.due) else {
            return;
        };
        self.release.kill();
        self.result = super::super::result::ResultState::Failed;
        cx.emit(ServiceEvent(Effect::RefreshMounts));
        cx.emit(ServiceEvent(Effect::Say {
            note: Note::new("network.unmount_failed", &[]),
            origin: hung.origin,
        }));
    }
}
