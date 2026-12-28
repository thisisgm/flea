//! The Columns window events: watched peek replies and changes, and the one timer behind the landing's deadlines.
use super::{flush, with_area};
use crate::{backend::Event, columns::peeks::Peeked, state::Shell};
use gpui::{Context, Window};

impl Shell {
    pub(super) fn columns_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(columns) = self.panes[0]
            .as_ref()
            .and_then(|host| host.columns.as_ref())
        {
            columns.paint_pending.set(false);
        }
        if self.shown_view() != super::View::Columns {
            return;
        }
        if let Some(host) = self.panes[0].as_mut() {
            with_area(host, |_, _, _| {});
        }
        self.arm_columns(window, cx);
        cx.notify();
    }

    /// None leaves the event to the next owner; otherwise Columns took it, and the value says whether it changed the frame.
    pub(crate) fn columns_event(
        &mut self,
        side: usize,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        // A page that opened since the last frame hides the columns already.
        self.park_covered_columns();
        let host = self.panes.get_mut(side).and_then(Option::as_mut)?;
        let now = host.pane.now();
        match event {
            Event::Peeked(document) => {
                if let Some(reply) = Peeked::from_json(document) {
                    match reply {
                        Ok(reply) => {
                            with_area(host, |columns, pane, ports| {
                                if document.get("superseded").and_then(|flag| flag.as_bool())
                                    == Some(true)
                                {
                                    columns.area.peek_superseded(&reply, &pane);
                                    return;
                                }
                                let landed = columns.area.peeked(&reply, &pane, ports, now);
                                if landed == crate::columns::peeks::Landed::StaleOrder
                                    && columns.area.visible
                                    && columns.area.drawn.contains(&reply.path)
                                {
                                    columns.area.ask(&pane.lens, &reply.path, false, false);
                                }
                                columns.seen = None;
                            });
                            // A page over Columns, or another view, has nothing of this reply to draw.
                            if !host.columns.as_ref().is_some_and(|c| c.area.visible) {
                                return Some(false);
                            }
                        }
                        Err(key) => host.record_error(
                            crate::backend::Failure {
                                key,
                                detail: String::new(),
                            },
                            &self.locale,
                        ),
                    }
                }
            }
            Event::Changed { path } => {
                if !host.columns.as_ref().is_some_and(|c| c.area.visible) {
                    return None;
                }
                let state = |host: &crate::window::pane::PaneHost| {
                    host.columns.as_ref().map(|c| {
                        (
                            host.stopped,
                            c.area.landing.version,
                            c.area.peeks.version,
                            c.seen.is_some(),
                            c.entering,
                            c.area.host.fallback_at,
                            (c.area.host.shown.has_row, c.area.host.shown.is_dir),
                            std::rc::Rc::as_ptr(c.area.tracks()),
                        )
                    })
                };
                let before = state(host);
                with_area(host, |columns, pane, _| {
                    columns.area.changed(path, &pane.lens);
                });
                flush(host, &self.locale);
                let changed = state(host) != before;
                self.arm_columns(window, cx);
                if changed {
                    cx.notify();
                }
                return None;
            }
            Event::Drained | Event::Failed(_) => {
                if let Some(columns) = &mut host.columns {
                    columns.timer = None;
                }
                return None;
            }
            _ => return None,
        }
        flush(host, &self.locale);
        self.arm_columns(window, cx);
        cx.notify();
        Some(true)
    }

    pub(super) fn arm_columns(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(host) = self.panes[0].as_mut() else {
            return;
        };
        let Some(columns) = host.columns.as_mut() else {
            return;
        };
        let due = columns
            .area
            .next_deadline()
            .filter(|_| columns.area.visible && !host.stopped);
        let Some(due) = due else {
            columns.timer = None;
            return;
        };
        if columns.timer.as_ref().is_some_and(|(at, _)| *at == due) {
            return;
        }
        let wait = due.saturating_sub(host.pane.now());
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait))
                .await;
            let _ = cx.update(|window, cx| {
                this.update(cx, |shell, cx| {
                    // What falls due under a page is settled by the frame that reveals the columns.
                    if shell.park_covered_columns() {
                        return;
                    }
                    if let Some(host) = shell.panes[0].as_mut() {
                        let now = host.pane.now();
                        with_area(host, |columns, pane, ports| {
                            columns.timer = None;
                            columns.area.tick(&pane, ports, now);
                        });
                        flush(host, &shell.locale);
                    }
                    shell.arm_columns(window, cx);
                    cx.notify();
                })
            });
        });
        columns.timer = Some((due, task));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::columns_tests::host;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn visible_columns_change_flushes_repeek_without_notifying_shell() {
        let mut cx = host::context();
        let (handle, _requests) = host::open(&mut cx, "/rows");
        host::change(&mut cx, handle, |shell, window, cx| {
            host::peek(shell, "/rows/d01", &[("before", true)], false, window, cx);
            host::settle(shell, window, cx);
        });
        host::frame(&mut cx, handle);
        let notifications = Rc::new(Cell::new(0));
        let heard = Rc::clone(&notifications);
        let _sub = cx.update(|app| {
            let entity = handle.entity(app).expect("columns shell");
            app.observe(&entity, move |_, _| heard.set(heard.get() + 1))
        });
        host::change(&mut cx, handle, |shell, window, cx| {
            let before = shell.panes[0]
                .as_ref()
                .unwrap()
                .columns
                .as_ref()
                .unwrap()
                .area
                .peeks
                .pending
                .len();
            assert!(shell
                .columns_event(
                    0,
                    &Event::Changed {
                        path: "/rows/d01".into(),
                    },
                    window,
                    cx,
                )
                .is_none());
            let area = &shell.panes[0]
                .as_ref()
                .unwrap()
                .columns
                .as_ref()
                .unwrap()
                .area;
            assert_eq!(area.peeks.pending.len(), before + 1);
            assert!(area.outbox.is_empty(), "re-peek request was flushed");
        });
        assert_eq!(notifications.get(), 0, "re-peek ask draws nothing yet");
    }

    #[test]
    fn visible_columns_change_notifies_when_overdue_loading_deadline_releases_rows() {
        use crate::columns::{geometry::Slot, TrackState};
        use std::time::Duration;

        let mut cx = host::context();
        let (handle, _requests) = host::open(&mut cx, "/srv/a/b/c");
        host::frame(&mut cx, handle);
        host::advance(
            &mut cx,
            handle,
            Duration::from_millis(crate::pane::swap::CAP_MS + 20),
        );
        host::change(&mut cx, handle, |shell, _, _| {
            let host = shell.panes[0].as_mut().unwrap();
            let now = host.pane.now();
            with_area(host, |columns, pane, ports| {
                columns.timer = None;
                columns.area.tick(&pane, ports, now);
            });
        });
        host::frame(&mut cx, handle);
        host::change(&mut cx, handle, |shell, window, cx| {
            host::peek(
                shell,
                "/srv/a/b/c/d01",
                &[("ready", false)],
                false,
                window,
                cx,
            );
        });
        host::frame(&mut cx, handle);
        host::change(&mut cx, handle, |shell, _, _| {
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let child = columns
                .area
                .tracks()
                .iter()
                .find(|v| v.slot == Slot::Child)
                .unwrap();
            assert_eq!(
                child.state,
                TrackState::Loading,
                "child stays held behind loading floor before deadline"
            );
        });
        host::advance(&mut cx, handle, Duration::from_secs(2));
        let notifications = Rc::new(Cell::new(0));
        let heard = Rc::clone(&notifications);
        let _sub = cx.update(|app| {
            let entity = handle.entity(app).expect("columns shell");
            app.observe(&entity, move |_, _| heard.set(heard.get() + 1))
        });
        host::change(&mut cx, handle, |shell, window, cx| {
            assert!(shell
                .columns_event(
                    0,
                    &Event::Changed {
                        path: "/srv/a/b/c/d01".into(),
                    },
                    window,
                    cx,
                )
                .is_none());
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let child = columns
                .area
                .tracks()
                .iter()
                .find(|v| v.slot == Slot::Child)
                .unwrap();
            assert_eq!(child.state, TrackState::Rows);
        });
        assert!(
            notifications.get() > 0,
            "releasing ready rows on an overdue loading deadline must notify"
        );
    }
}
