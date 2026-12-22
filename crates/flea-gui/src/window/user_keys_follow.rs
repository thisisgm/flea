use super::{read, KeyRead, Shell, Stamp};
use crate::dirwake;
use flea::keys::user;
use gpui::{Context, Window};
use std::{path::Path, time::Duration};

#[cfg(test)]
#[path = "user_keys_watch_tests.rs"]
mod watch_tests;

#[cfg(test)]
#[path = "user_keys_race_tests.rs"]
mod race_tests;

const FALLBACK_POLL: Duration = Duration::from_secs(2);

fn watch(path: &Path) -> (Option<dirwake::DirWake>, async_channel::Receiver<()>) {
    watch_with_mounts(
        path,
        FALLBACK_POLL,
        dirwake::MountEvents::Kernel(Default::default()),
    )
}

fn watch_with_mounts(
    path: &Path,
    tick: Duration,
    mounts: dirwake::MountEvents,
) -> (Option<dirwake::DirWake>, async_channel::Receiver<()>) {
    let (send, receiver) = async_channel::bounded(1);
    let dirs = dirwake::DirWatch::file(path).into_iter().collect();
    let wake = dirwake::start_mounts(
        "user-keys",
        dirs,
        tick,
        move || {
            !matches!(
                send.try_send(()),
                Err(async_channel::TrySendError::Closed(()))
            )
        },
        mounts,
    )
    .map_err(|error| eprintln!("flea-gui: user-keys wake: {error}; changes wait for the poll"))
    .ok();
    (wake, receiver)
}

impl Shell {
    /// Starts the live key file watch once per window; the path comes from the config home unless a test set one.
    pub(crate) fn follow_user_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_user_keys_with(window, cx, watch, |path, last| {
            let reliable = flea::mount_table::inotify_reliable(path);
            (reliable, read(path, last))
        });
    }

    fn follow_user_keys_with(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        start_watch: impl FnOnce(&Path) -> (Option<dirwake::DirWake>, async_channel::Receiver<()>)
            + Send
            + 'static,
        source: impl Fn(&Path, Option<Stamp>) -> (bool, KeyRead) + Clone + Send + 'static,
    ) {
        if self.user_keys.watch.is_some() {
            return;
        }
        // A test names its own file, so no test reads the build host's config home.
        if cfg!(test) && self.user_keys.path.is_none() {
            return;
        }
        if self.user_keys.path.is_none() {
            self.user_keys.path = flea::userfile::config_home()
                .ok()
                .map(|home| home.join(user::FILE));
        }
        let Some(path) = self.user_keys.path.clone() else {
            return;
        };
        let shell = cx.entity().downgrade();
        let handle = window.window_handle();
        self.user_keys.layout_watch = Some(cx.on_keyboard_layout_change(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.user_keys_changed(window, cx));
            });
        }));
        self.user_keys.watch = Some(cx.spawn_in(window, async move |this, cx| {
            let watched_path = path.clone();
            let (wake, changes) = cx
                .background_executor()
                .spawn(async move { start_watch(&watched_path) })
                .await;
            loop {
                let Ok(last) = this.update(cx, |shell, _| shell.user_keys.stamp) else {
                    break;
                };
                let path = path.clone();
                let source = source.clone();
                let (reliable, changed) = cx
                    .background_executor()
                    .spawn(async move { source(&path, last) })
                    .await;
                let current = changed.as_ref().map_or(last, |(stamp, ..)| *stamp);
                if let Some((stamp, keys, seen)) = changed {
                    wake.iter().for_each(dirwake::DirWake::found_change);
                    let applied = this.update_in(cx, |shell, window, cx| {
                        if shell.user_keys.stamp != last {
                            return false;
                        }
                        shell.user_keys.stamp = stamp;
                        shell.user_keys.seen = seen;
                        shell.user_keys.facts.keys = keys;
                        shell.user_keys_changed(window, cx);
                        true
                    });
                    match applied {
                        Ok(true) => {}
                        // A save moved the stamp while this read ran, and its wake may be the one this pass
                        // took: read again from the new stamp before waiting for another.
                        Ok(false) => continue,
                        Err(_) => break,
                    }
                }
                if wake.is_none() {
                    cx.background_executor().timer(FALLBACK_POLL).await;
                } else {
                    let result = if !reliable || current == Some(Stamp::Retry) {
                        futures_lite::future::or(async { changes.recv().await }, async {
                            cx.background_executor().timer(FALLBACK_POLL).await;
                            Ok(())
                        })
                        .await
                    } else {
                        changes.recv().await
                    };
                    if result.is_err() {
                        break;
                    }
                }
            }
        }));
    }
}
