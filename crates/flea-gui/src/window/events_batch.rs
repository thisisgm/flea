use super::*;
use crate::window::{lifecycle::Phase, pane::PaneHost};
use async_channel::Receiver;
use std::rc::Rc;

const MAX_BATCH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BatchEnd {
    Continue,
    Failed,
    Drained,
    Stale,
}

fn deliver(
    first: BackendEvent,
    replies: &Receiver<BackendEvent>,
    mut receive: impl FnMut(BackendEvent) -> bool,
) -> BatchEnd {
    let events = std::iter::once(first).chain(std::iter::from_fn(|| replies.try_recv().ok()));
    for event in events.take(MAX_BATCH) {
        let end = match event {
            BackendEvent::Failed(_) => BatchEnd::Failed,
            BackendEvent::Drained => BatchEnd::Drained,
            _ => BatchEnd::Continue,
        };
        if !receive(event) {
            return BatchEnd::Stale;
        }
        if end != BatchEnd::Continue {
            return end;
        }
    }
    BatchEnd::Continue
}

impl Shell {
    pub(super) fn refresh_sheet_after_reply(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.sheet.is_some() && side == self.focus_side {
            self.sync_palette_menu(window, cx);
            self.refresh_sheet_sources(cx);
        } else if side != self.focus_side {
            self.refresh_job_palette(cx);
        }
    }

    /// Takes one event and says whether the window has anything new to draw; an ended backend always has.
    pub(super) fn receive_drawn(
        &mut self,
        side: usize,
        event: BackendEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let terminal = matches!(event, BackendEvent::Failed(_) | BackendEvent::Drained);
        self.receive_one(side, event, window, cx) || terminal
    }

    pub(super) fn backend_drained(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.panes[side].as_mut() {
            host.stopped = true;
            host.cancel_pending_input();
            host.nav.reset_paths();
            host.backend = None;
            self.surfaces[side].invalidate_state();
        }
        self.chrome.jumps[side] = 0;
        self.retire_status_owner(side, window, cx);
        self.flush_pending_ipc(true, window, cx);
        self.lifecycle.drained(side);
        if self.lifecycle.phase() == Phase::Closed {
            window.remove_window();
        }
    }

    pub(crate) fn backend_reader(
        side: usize,
        host: &mut PaneHost,
        replies: Receiver<BackendEvent>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Task<()> {
        // Keep the reader identity across failure and drain until a new reader is installed.
        let token = Rc::new(());
        host.backend_reader_token = Some(Rc::clone(&token));
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = replies.recv().await {
                let result = cx.update(|window, cx| {
                    this.update(cx, |shell, cx| {
                        shell.receive_batch(side, &token, event, &replies, window, cx)
                    })
                });
                if !matches!(result, Ok(Ok(false))) {
                    break;
                }
            }
        })
    }

    fn receive_batch(
        &mut self,
        side: usize,
        token: &Rc<()>,
        first: BackendEvent,
        replies: &Receiver<BackendEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut delivered = false;
        let mut received = false;
        let ended = deliver(first, replies, |event| {
            let current = self.panes[side]
                .as_ref()
                .and_then(|host| host.backend_reader_token.as_ref())
                .is_some_and(|current| Rc::ptr_eq(current, token));
            if current {
                delivered = true;
                received |= self.receive_drawn(side, event, window, cx);
            }
            current
        });
        if delivered {
            self.refresh_sheet_after_reply(side, window, cx);
        }
        if received {
            cx.notify();
        }
        matches!(ended, BatchEnd::Drained | BatchEnd::Stale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{state::constructor_fixture::isolated_services, window::navigate::Step};

    fn reply() -> BackendEvent {
        BackendEvent::Reply(flea::protocol::Reply::Other)
    }

    fn failed() -> BackendEvent {
        BackendEvent::Failed(Failure {
            key: "window.backend_reader",
            detail: "fixture EOF".into(),
        })
    }

    #[test]
    fn batch_drains_only_its_limit_and_stops_at_the_terminal_event() {
        let (send, replies) = async_channel::unbounded();
        for _ in 0..MAX_BATCH {
            send.try_send(reply()).unwrap();
        }
        send.try_send(BackendEvent::Drained).unwrap();
        send.try_send(reply()).unwrap();
        let mut delivered = 0;
        assert_eq!(
            deliver(reply(), &replies, |_| {
                delivered += 1;
                true
            }),
            BatchEnd::Continue
        );
        assert_eq!(delivered, MAX_BATCH);
        assert_eq!(
            deliver(replies.try_recv().unwrap(), &replies, |_| {
                delivered += 1;
                true
            }),
            BatchEnd::Drained
        );
        assert_eq!(delivered, MAX_BATCH + 2);
        assert_eq!(replies.len(), 1);
    }

    fn installed_reader(
        cx: &mut gpui::TestAppContext,
    ) -> (
        gpui::Entity<Shell>,
        &mut gpui::VisualTestContext,
        async_channel::Sender<BackendEvent>,
    ) {
        let (backend, requests) = crate::backend::Backend::test_channel();
        let send = backend.test_output();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let replies = backend.replies.clone();
            let mut shell = crate::state::tests::shell_with(backend, cx);
            let host = shell.panes[0].as_mut().unwrap();
            host.reader = Some(Shell::backend_reader(0, host, replies, window, cx));
            cx.on_release(move |_, _| drop(requests)).detach();
            shell
        });
        cx.run_until_parked();
        (shell, cx, send)
    }

    fn assert_one_notification(
        shell: &gpui::Entity<Shell>,
        cx: &mut gpui::VisualTestContext,
        send: async_channel::Sender<BackendEvent>,
    ) {
        use std::cell::Cell;
        const REPLIES: usize = MAX_BATCH / 2;
        let notifications = Rc::new(Cell::new(0));
        let heard = Rc::clone(&notifications);
        let _subscription =
            cx.update(|_, app| app.observe(shell, move |_, _| heard.set(heard.get() + 1)));
        for _ in 0..REPLIES {
            send.try_send(reply()).unwrap();
        }
        cx.run_until_parked();
        assert_eq!(send.len(), 0);
        assert_eq!(
            notifications.get(),
            1,
            "per-event notification would be {REPLIES}"
        );
    }

    #[gpui::test]
    fn a_burst_of_stale_answers_leaves_the_shell_still(cx: &mut gpui::TestAppContext) {
        use crate::list::sizes::Reply;
        use std::cell::Cell;
        let (shell, cx, send) = installed_reader(cx);
        let notifications = Rc::new(Cell::new(0));
        let heard = Rc::clone(&notifications);
        let _subscription =
            cx.update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
        for row in 0..MAX_BATCH / 2 {
            send.try_send(BackendEvent::ListDetails(Reply::Sized {
                listing: Some(usize::MAX),
                row,
                size: crate::navigation::sort::Size::bytes(1, false),
                took: Default::default(),
            }))
            .unwrap();
            send.try_send(BackendEvent::Paths(Vec::new())).unwrap();
        }
        cx.run_until_parked();
        assert_eq!(send.len(), 0);
        assert_eq!(notifications.get(), 0, "nothing on screen changed");
        send.try_send(failed()).unwrap();
        cx.run_until_parked();
        assert!(
            notifications.get() > 0,
            "a failure always reaches the window"
        );
    }

    // Another program writing: the lines and the re-list they start draw nothing until its rows land.
    #[gpui::test]
    fn a_changed_folder_paints_nothing_before_its_rows_land(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, time::Duration};
        let (shell, cx, send) = installed_reader(cx);
        let notifications = Rc::new(Cell::new(0));
        let heard = Rc::clone(&notifications);
        let _subscription =
            cx.update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
        for _ in 0..5 {
            let path = "/files".into();
            send.try_send(BackendEvent::Changed { path }).unwrap();
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        let lists = |shell: &Shell| shell.panes[0].as_ref().unwrap().nav.counters.lists;
        assert_eq!(shell.read_with(cx, |shell, _| lists(shell)), 1);
        let listed = shell.read_with(cx, |shell, _| {
            let path = "/files".into();
            let reply = flea::protocol::Reply::Listed { path, total: 3 };
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            BackendEvent::test_listed(reply, Default::default(), pane)
        });
        send.try_send(listed).unwrap();
        cx.run_until_parked();
        assert_eq!(notifications.get(), 0, "nothing on screen changed");
    }

    #[gpui::test]
    fn a_ready_burst_notifies_the_mounted_shell_once(cx: &mut gpui::TestAppContext) {
        let (shell, cx, send) = installed_reader(cx);
        assert_one_notification(&shell, cx, send);
    }

    #[gpui::test]
    fn backend_recovery_batches_a_ready_burst_after_respawn(cx: &mut gpui::TestAppContext) {
        cx.update(isolated_services);
        let (shell, cx, old) = installed_reader(cx);
        old.try_send(failed()).unwrap();
        old.try_send(BackendEvent::Drained).unwrap();
        cx.run_until_parked();
        let send = cx.update(|window, app| {
            shell.update(app, |shell, cx| {
                assert!(shell.panes[0].as_ref().unwrap().stopped);
                assert_eq!(shell.step(0, Step::Retry, window, cx), Ok(true));
                shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .backend
                    .as_ref()
                    .unwrap()
                    .test_output()
            })
        });
        cx.run_until_parked();
        assert_one_notification(&shell, cx, send);
    }

    #[gpui::test]
    fn mid_batch_respawn_rejects_old_failure_and_drain(cx: &mut gpui::TestAppContext) {
        cx.update(isolated_services);
        for trailing in [
            [failed(), BackendEvent::Drained],
            [BackendEvent::Drained, failed()],
        ] {
            let (shell, cx, old) = installed_reader(cx);
            let request = shell.update(cx, |shell, cx| {
                // A creation in another folder opens its parent, respawning a stopped pane.
                shell.panes[0].as_mut().unwrap().stopped = true;
                shell
                    .fileops_creation_requested(0, "made", "/next", cx)
                    .unwrap()
            });
            old.try_send(BackendEvent::Producer(format!(
                r#"{{"t":"menuaction","op":"creation","kind":"made","id":{request},"ok":true,"path":"/next/new"}}"#
            )))
            .unwrap();
            for event in trailing {
                old.try_send(event).unwrap();
            }
            cx.run_until_parked();
            shell.read_with(cx, |shell, _| {
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.restarts.len(), 1);
                assert_eq!(host.pane.place(), "/next");
                assert!(!host.stopped);
                assert!(host.backend.is_some());
                assert!(host.error.is_none());
            });
        }
    }

    #[gpui::test]
    fn the_installed_reader_reports_failure_and_later_closes(cx: &mut gpui::TestAppContext) {
        for (preceding, separate) in [(0, false), (0, true), (MAX_BATCH - 1, false)] {
            let (shell, cx, send) = installed_reader(cx);
            for _ in 0..preceding {
                send.try_send(reply()).unwrap();
            }
            send.try_send(failed()).unwrap();
            if separate {
                cx.run_until_parked();
                assert!(shell.read_with(cx, |shell, _| shell.panes[0]
                    .as_ref()
                    .unwrap()
                    .error
                    .is_some()));
                cx.update(|window, app| {
                    shell.update(app, |shell, cx| {
                        assert!(!shell.close(window, cx));
                        assert_eq!(
                            shell.lifecycle.phase(),
                            crate::window::lifecycle::Phase::Draining
                        );
                    })
                });
            }
            send.try_send(BackendEvent::Drained).unwrap();
            cx.run_until_parked();
            if separate {
                assert!(shell.read_with(cx, |shell, _| shell.lifecycle.phase()
                    == crate::window::lifecycle::Phase::Closed));
                continue;
            }
            cx.update(|window, app| {
                shell.update(app, |shell, cx| {
                    let host = shell.panes[0].as_ref().unwrap();
                    assert!(host.error.is_some(), "the backend failure was reported");
                    assert!(host.backend.is_none());
                    assert!(shell.close(window, cx));
                    assert_eq!(
                        shell.lifecycle.phase(),
                        crate::window::lifecycle::Phase::Closed
                    );
                })
            });
        }
    }
}
