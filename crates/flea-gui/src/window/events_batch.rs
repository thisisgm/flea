use super::*;
use crate::window::lifecycle::Phase;
use async_channel::Receiver;

const MAX_BATCH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BatchEnd {
    Continue,
    Failed,
    Drained,
}

fn deliver(
    first: BackendEvent,
    replies: &Receiver<BackendEvent>,
    mut receive: impl FnMut(BackendEvent),
) -> BatchEnd {
    let events = std::iter::once(first).chain(std::iter::from_fn(|| replies.try_recv().ok()));
    for event in events.take(MAX_BATCH) {
        let end = match event {
            BackendEvent::Failed(_) => BatchEnd::Failed,
            BackendEvent::Drained => BatchEnd::Drained,
            _ => BatchEnd::Continue,
        };
        receive(event);
        if end != BatchEnd::Continue {
            return end;
        }
    }
    BatchEnd::Continue
}

impl Shell {
    pub(super) fn backend_drained(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.panes[side].as_mut() {
            host.stopped = true;
            host.backend = None;
            self.surfaces[side].invalidate_state();
        }
        self.chrome.jumps[side] = 0;
        self.retire_status_owner(side, window, cx);
        self.lifecycle.drained(side);
        if self.lifecycle.phase() == Phase::Closed {
            window.remove_window();
        }
    }

    pub(crate) fn backend_reader(
        side: usize,
        replies: Receiver<BackendEvent>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = replies.recv().await {
                let result = cx.update(|window, cx| {
                    this.update(cx, |shell, cx| {
                        shell.receive_batch(side, event, &replies, window, cx)
                    })
                });
                if !matches!(result, Ok(Ok(false))) {
                    break;
                }
            }
        })
    }

    pub(crate) fn receive_batch(
        &mut self,
        side: usize,
        first: BackendEvent,
        replies: &Receiver<BackendEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ended = deliver(first, replies, |event| {
            self.receive_one(side, event, window, cx)
        });
        cx.notify();
        ended == BatchEnd::Drained
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_drains_only_its_limit_and_stops_at_the_terminal_event() {
        let (send, replies) = async_channel::unbounded();
        let reply = || BackendEvent::Reply(flea::protocol::Reply::Other);
        for _ in 0..MAX_BATCH {
            send.try_send(reply()).unwrap();
        }
        send.try_send(BackendEvent::Drained).unwrap();
        send.try_send(reply()).unwrap();
        let mut delivered = 0;
        assert_eq!(
            deliver(reply(), &replies, |_| delivered += 1),
            BatchEnd::Continue
        );
        assert_eq!(delivered, MAX_BATCH);
        assert_eq!(
            deliver(replies.try_recv().unwrap(), &replies, |_| {
                delivered += 1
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
            let reader = Shell::backend_reader(0, backend.replies.clone(), window, cx);
            let mut shell = crate::state::tests::shell_with(backend, cx);
            shell.panes[0].as_mut().unwrap().reader = Some(reader);
            cx.on_release(move |_, _| drop(requests)).detach();
            shell
        });
        cx.run_until_parked();
        (shell, cx, send)
    }

    #[gpui::test]
    fn a_ready_burst_notifies_the_mounted_shell_once(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, rc::Rc};
        const REPLIES: usize = MAX_BATCH / 2;
        let (shell, cx, send) = installed_reader(cx);
        let notifications = Rc::new(Cell::new(0));
        let heard = Rc::clone(&notifications);
        let _subscription =
            cx.update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
        for _ in 0..REPLIES {
            send.try_send(BackendEvent::Reply(flea::protocol::Reply::Other))
                .unwrap();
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
    fn the_installed_reader_reports_failure_and_later_closes(cx: &mut gpui::TestAppContext) {
        for (preceding, separate) in [(0, false), (0, true), (MAX_BATCH - 1, false)] {
            let (shell, cx, send) = installed_reader(cx);
            for _ in 0..preceding {
                send.try_send(BackendEvent::Reply(flea::protocol::Reply::Other))
                    .unwrap();
            }
            send.try_send(BackendEvent::Failed(crate::backend::Failure {
                key: "window.backend_reader",
                detail: "fixture EOF".into(),
            }))
            .unwrap();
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
