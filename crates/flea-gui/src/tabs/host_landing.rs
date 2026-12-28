use super::super::{bar, trace, transfer};
use crate::state::Shell;
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn tab_landed(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes[side]
            .as_ref()
            .is_none_or(|host| host.pane.busy())
        {
            return;
        }
        self.guard_tab_landing(side);
        self.with_tabs(|_, panes| {
            panes.visit(side, &mut |tabs, pane| tabs.apply_pending(pane));
        });
        let now = self.tab_now();
        self.with_tabs(|bar, panes| bar.drain_lifts(panes, now));
        self.settle_tear_off_launch(side);
        self.run_navigation(side, window, cx);
        self.remember_tabs();
        self.adopt_tab_view(window, cx);
        self.pump_tab_acks(cx);
        self.publish_tab_notices(cx);
    }

    pub(crate) fn settle_tear_off_launch(&mut self, side: usize) {
        let Some(host) = &self.panes[side] else {
            return;
        };
        if host.pane.busy() {
            return;
        }
        let success = matches!(
            host.pane.state.kind,
            crate::pane::Kind::Ready | crate::pane::Kind::Empty
        );
        let locating = self.strip.tabs[side]
            .tabs
            .as_ref()
            .is_some_and(|tabs| !tabs.pending.locate_path.is_empty());
        if locating {
            return;
        }
        if success && let Some((pid, token)) = self.strip.launch.opened(&host.path) {
            self.strip.bar.send_taken(&pid, &token);
        }
    }

    pub(crate) fn tab_located(&mut self, side: usize, located: &crate::backend::Located) -> bool {
        if located.id.is_some() {
            return false;
        }
        let pending = self.strip.tabs[side].tabs.as_ref().is_some_and(|tabs| {
            tabs.pending.locate_path == located.path && !located.path.is_empty()
        });
        self.with_tabs(|_, panes| {
            panes.visit(side, &mut |tabs, pane| {
                tabs.located(
                    pane,
                    &located.path,
                    &located.directory,
                    usize::try_from(located.index).ok(),
                )
            });
        });
        pending
    }

    /// A peeked line is every owner's to read; the strip takes only the reserved check it asked for, and says so.
    pub(crate) fn tab_peeked(
        &mut self,
        side: usize,
        document: &flea::jsondoc::Json,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(reply) = transfer::peeked(document) else {
            return false;
        };
        if self.strip.bar.pending.is_none() {
            return false;
        }
        let settled = self.with_tabs(|bar, panes| {
            bar.on_peeked(
                panes,
                side,
                &reply.path,
                reply.hidden,
                reply.read_failed,
                reply.hidden_last,
                reply.first,
            )
        });
        if settled {
            self.tabs_changed(window, cx);
            self.pump_tab_acks(cx);
        }
        settled
    }

    fn pump_tab_acks(&mut self, cx: &mut Context<Self>) {
        let Some((pid, token)) = self.strip.bar.pump_taken() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    let reply = crate::ipc::tabs::send_taken(&pid, &token);
                    trace::stage("taken-sent", || {
                        let said = format!("{}{}", reply.stdout, reply.stderr);
                        format!(
                            "target={pid} token={token} code={} reply={}",
                            reply.code,
                            said.trim()
                        )
                    });
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell.strip.bar.ack_running = false;
                shell.pump_tab_acks(cx);
            });
        })
        .detach();
    }

    pub(crate) fn tab_timer(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.strip.timer.is_some()
            || (self.strip.bar.pending.is_none() && self.strip.bar.lifts.is_empty())
        {
            return;
        }
        self.strip.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(bar::ACK_POLL_MS))
                .await;
            let _ = cx.update(|window, cx| {
                this.update(cx, |shell, cx| {
                    shell.strip.timer = None;
                    let now = shell.panes[shell.focus_side]
                        .as_ref()
                        .map_or(0, |host| host.pane.now());
                    shell.with_tabs(|bar, panes| {
                        bar.expire(panes, now);
                        bar.drain_lifts(panes, now);
                    });
                    shell.tabs_changed(window, cx);
                })
            });
        }));
    }
}
