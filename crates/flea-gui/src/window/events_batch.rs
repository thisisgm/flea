use super::*;
use async_channel::Receiver;

const MAX_BATCH: usize = 64;

fn deliver(
    first: BackendEvent,
    replies: &Receiver<BackendEvent>,
    mut receive: impl FnMut(BackendEvent),
) -> bool {
    let events = std::iter::once(first).chain(std::iter::from_fn(|| replies.try_recv().ok()));
    for event in events.take(MAX_BATCH) {
        let terminal = matches!(event, BackendEvent::Drained | BackendEvent::Failed(_));
        receive(event);
        if terminal {
            return true;
        }
    }
    false
}

impl Shell {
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
        ended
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
        assert!(!deliver(reply(), &replies, |_| delivered += 1));
        assert_eq!(delivered, MAX_BATCH);
        assert!(deliver(replies.try_recv().unwrap(), &replies, |_| {
            delivered += 1
        }));
        assert_eq!(delivered, MAX_BATCH + 2);
        assert_eq!(replies.len(), 1);
    }

    #[gpui::test]
    fn a_ready_burst_notifies_the_mounted_shell_once(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, rc::Rc};
        let (backend, _) = crate::backend::Backend::test_channel();
        let (shell, cx) = cx.add_window_view(|_, cx| crate::state::tests::shell_with(backend, cx));
        cx.run_until_parked();
        let notifications = Rc::new(Cell::new(0));
        let heard = Rc::clone(&notifications);
        let _subscription =
            cx.update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
        let (send, receive) = async_channel::unbounded();
        let reply = || BackendEvent::Reply(flea::protocol::Reply::Other);
        for _ in 0..31 {
            send.try_send(reply()).unwrap();
        }
        cx.update(|window, app| {
            shell.update(app, |shell, cx| {
                assert!(!shell.receive_batch(0, reply(), &receive, window, cx));
            })
        });
        assert!(receive.is_empty());
        assert_eq!(notifications.get(), 1);
    }
}
