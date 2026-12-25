use super::{Closed, Response};
use crate::state::Shell;
use flea::{jsondoc::Json, ui_logic_status_feedback::status::Hint};
use gpui::{Context, Window};

fn shelf_request(paths: Vec<String>) -> Json {
    Json::Obj(vec![
        ("op".into(), Json::Str("shelf".into())),
        ("action".into(), Json::Str("add".into())),
        (
            "paths".into(),
            Json::Arr(paths.into_iter().map(Json::Str).collect()),
        ),
    ])
}

impl Shell {
    pub(crate) fn plugin_shelve(
        &mut self,
        side: usize,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = paths.len();
        let target = self.plugins.host.clone().and_then(|host| {
            let read = host.read(cx);
            let plugin = read.plugins.iter().find(|p| {
                p.enabled && p.failure.is_none() && p.manifest.block("shelf").is_some()
            })?;
            let waiting = !read.healthy(plugin) && read.has_pending(&plugin.manifest.id);
            Some((host, plugin.manifest.id.clone(), waiting))
        });
        let Some((host, plugin, waiting)) = target else {
            let sentence = self.locale.catalog.tr("menu.shelf.refused");
            self.owner_notice(side, &sentence, true, Hint::None, cx);
            return;
        };
        let payload = shelf_request(paths);
        if !waiting {
            let receiver = host.update(cx, |host, cx| host.request_wait(&plugin, payload, cx));
            let Some(receiver) = receiver else {
                let sentence = self.locale.catalog.tr("menu.shelf.refused");
                self.owner_notice(side, &sentence, true, Hint::None, cx);
                return;
            };
            self.finish_plugin_shelve(side, count, receiver, window, cx);
            return;
        }
        // A startup ready probe is already in flight for this shelf plugin; wait for it so the
        // shelf request does not collide with startup and fail with busy.
        let (ready_tx, ready_rx) = async_channel::bounded::<Result<(), String>>(1);
        let closed_tx = ready_tx.clone();
        let watched = plugin.clone();
        let reply_sub = cx.subscribe(&host, move |_, host, response: &Response, cx| {
            if response.plugin == watched && !host.read(cx).has_pending(&watched) {
                let outcome = if response.ok {
                    Ok(())
                } else {
                    Err(response.error.clone())
                };
                let _ = ready_tx.try_send(outcome);
            }
        });
        let closed_sub = cx.subscribe(&host, move |_, _, _: &Closed, _| {
            let _ = closed_tx.try_send(Err(String::new()));
        });
        cx.spawn_in(window, async move |this, cx| {
            let ready = ready_rx.recv().await;
            drop((reply_sub, closed_sub));
            let receiver = match ready {
                Ok(Ok(())) => host.update(cx, |host, cx| {
                    let active = host
                        .plugins
                        .iter()
                        .any(|p| p.manifest.id == plugin && p.enabled && p.failure.is_none());
                    active
                        .then(|| host.request_wait(&plugin, payload, cx))
                        .flatten()
                }),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |shell, cx| {
                        let sentence = if error.is_empty() {
                            shell.locale.catalog.tr("menu.shelf.refused")
                        } else {
                            error
                        };
                        shell.owner_notice(side, &sentence, true, Hint::None, cx);
                    });
                    return;
                }
                Err(_) => None,
            };
            let reply = match receiver {
                Some(receiver) => receiver.recv().await.ok(),
                None => None,
            };
            let _ = this.update(cx, |shell, cx| {
                shell.report_plugin_shelve(side, count, reply, cx);
            });
        })
        .detach();
    }

    fn finish_plugin_shelve(
        &mut self,
        side: usize,
        count: usize,
        receiver: async_channel::Receiver<Response>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let reply = receiver.recv().await.ok();
            let _ = this.update(cx, |shell, cx| {
                shell.report_plugin_shelve(side, count, reply, cx);
            });
        })
        .detach();
    }

    fn report_plugin_shelve(
        &mut self,
        side: usize,
        count: usize,
        reply: Option<Response>,
        cx: &mut Context<Self>,
    ) {
        let catalog = &self.locale.catalog;
        let (sentence, error) = match reply {
            Some(reply) if reply.ok && count == 1 => (catalog.tr("menu.shelf.added_one"), false),
            Some(reply) if reply.ok => (
                catalog.tr_args("menu.shelf.added_many", &[&count.to_string()]),
                false,
            ),
            Some(reply) if !reply.error.is_empty() => (reply.error, true),
            _ => (catalog.tr("menu.shelf.refused"), true),
        };
        self.owner_notice(side, &sentence, error, Hint::None, cx);
    }
}
