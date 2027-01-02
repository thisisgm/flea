//! Coalesce page turns while a plugin request or its candidate raster is outstanding.
use super::*;

impl Shell {
    pub(in crate::window::quick_look) fn quick_look_turn_plugin_page(
        &mut self,
        step: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(paging) = self
            .quick_look
            .as_mut()
            .filter(|card| card.view.read(cx).is_open())
            .and_then(|card| card.previewer.paging.as_mut())
        else {
            return;
        };
        paging.desired = paging
            .desired
            .saturating_add_signed(step)
            .min(paging.total - 1);
        self.request_plugin_page(window, cx);
    }

    fn request_plugin_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.quick_look.as_mut() else {
            return;
        };
        let Some(paging) = card.previewer.paging.as_mut() else {
            return;
        };
        if paging.in_flight.is_some() || paging.desired == paging.shown {
            return;
        }
        let (token, index) = (card.token, paging.desired);
        let (plugin, path, row) = (
            paging.plugin.clone(),
            paging.path.clone(),
            paging.row.clone(),
        );
        let request = plugin.request(request(&path, window), index);
        let host = crate::g2::plugins::service(cx);
        let receiver = host.update(cx, |host, cx| host.request_wait(&plugin.id, request, cx));
        let task = cx.spawn_in(window, async move |this, cx| {
            let answer = match receiver {
                Some(receiver) => receive(receiver, true, index, cx).await,
                None => None,
            };
            let stage = this.update_in(cx, |shell, window, cx| {
                shell.accept_plugin_page(token, index, window, cx).then(|| {
                    answer
                        .as_ref()
                        .and_then(|answer| shell.stage_plugin_picture(answer, window, cx))
                })
            });
            let Ok(Some(stage)) = stage else { return };
            let decoded = match stage {
                Some(task) => task.await.map(Some),
                None => Ok(None),
            };
            let _ = this.update_in(cx, |shell, window, cx| {
                if !shell.accept_plugin_page(token, index, window, cx) {
                    return;
                }
                if let (Some(answer), Ok(decoded)) = (answer, decoded) {
                    shell
                        .quick_look_plugin_answer(&row, &path, plugin, answer, decoded, window, cx);
                } else {
                    if let Some(paging) = shell
                        .quick_look
                        .as_mut()
                        .and_then(|card| card.previewer.paging.as_mut())
                    {
                        paging.in_flight = None;
                        paging.desired = paging.shown;
                    }
                    let visible = shell.quick_look.as_ref().is_some_and(|card| {
                        card.view
                            .update(cx, |view, cx| view.show_plugin_turn_failure(cx))
                    });
                    if !visible {
                        let message = shell.locale.catalog.tr("actions.preview.failed");
                        shell.status_note(&message, cx);
                    }
                }
            });
        });
        paging.in_flight = Some(Flight { index, _task: task });
    }

    fn accept_plugin_page(
        &mut self,
        token: u64,
        index: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.quick_look_current(token, cx) {
            return false;
        }
        let Some(paging) = self
            .quick_look
            .as_mut()
            .and_then(|card| card.previewer.paging.as_mut())
            .filter(|paging| {
                paging
                    .in_flight
                    .as_ref()
                    .is_some_and(|flight| flight.index == index)
            })
        else {
            return false;
        };
        if paging.desired == index {
            return true;
        }
        paging.in_flight = None;
        self.request_plugin_page(window, cx);
        false
    }
}
