//! One pane's commands to its plugin places. Listings answer in order; a plugin's long operations run beside them.
use super::{
    place::{enabled, refusal},
    place_jobs::{next_id, Jobs},
    place_model::*,
    place_ops::{Action, Completion},
    Host, Response,
};
use crate::{
    backend::{
        plugin_route::{Route, RouteRequests},
        Event,
    },
    state::Shell,
};
use async_channel::{Receiver, Sender};
use flea::{
    jsondoc::{self, Json},
    ui_logic_plugin_settings::wire::compact,
};
use futures_lite::future;
use gpui::{AsyncWindowContext, Entity, WeakEntity};
use std::{cell::RefCell, rc::Rc};

const UNAVAILABLE: &str = "Plugin is unavailable. Enable it in Settings, Plugins.";

/// One parsed command, with the route's epoch when the pane sent it.
struct Command {
    epoch: u64,
    line: String,
    doc: Json,
}

impl Command {
    // The pane's listing asked these, so an answer for a listing it has left is dropped.
    fn scoped(&self) -> bool {
        matches!(
            text(&self.doc, "c"),
            "list" | "window" | "sort" | "locate" | "paths"
        )
    }
}

#[derive(Clone)]
struct Place {
    shell: WeakEntity<Shell>,
    host: Entity<Host>,
    route: Route,
    output: Sender<Event>,
    model: Rc<RefCell<Model>>,
    jobs: Rc<RefCell<Jobs>>,
}

/// Reads every command as it arrives, so a cancel is never behind the operation it ends.
pub(super) async fn run(
    shell: WeakEntity<Shell>,
    host: Entity<Host>,
    route: Route,
    requests: RouteRequests,
    output: Sender<Event>,
    cx: &mut AsyncWindowContext,
) {
    let place = Place {
        shell,
        host,
        route,
        output,
        model: Rc::default(),
        jobs: Rc::default(),
    };
    let (backlog, commands) = async_channel::bounded(super::limits::PLACE_BACKLOG);
    let (moved, left) = async_channel::bounded(1);
    let served = place.clone();
    let _worker = cx.spawn(async move |cx| served.serve(commands, left, cx).await);
    while let Ok((epoch, line)) = requests.recv().await {
        let Ok(doc) = jsondoc::parse(&line) else {
            continue;
        };
        if text(&doc, "c") == "transfercancel" {
            place.cancel(num(&doc, "id"), cx);
            continue;
        }
        let list = text(&doc, "c") == "list";
        let command = Command { epoch, line, doc };
        if let Err(full) = backlog.try_send(command) {
            let command = full.into_inner();
            let error = refusal(&command.doc, "", "Plugin request queue is full.");
            if !place.answer(&command, vec![error]).await {
                return;
            }
        }
        if list {
            let _ = moved.try_send(());
        }
    }
}

impl Place {
    async fn serve(
        &self,
        commands: Receiver<Command>,
        left: Receiver<()>,
        cx: &mut AsyncWindowContext,
    ) {
        while let Ok(command) = commands.recv().await {
            if self.stale(&command) {
                continue;
            }
            let action = self.model.borrow_mut().command(&command.doc);
            let replies = match action {
                Ok(Action::Replies(replies)) => replies,
                Err(error) => vec![self.refused(&command, &error)],
                Ok(Action::Runtime {
                    plugin,
                    request,
                    completion: Completion::List,
                }) => {
                    if !self.list_turn(&command, &plugin, &left).await {
                        continue;
                    }
                    let answer = self.ask(&plugin, request, cx).await;
                    if self.stale(&command) {
                        continue;
                    }
                    match answer {
                        Ok(message) => self.model.borrow_mut().complete(
                            &command.doc,
                            &message,
                            Completion::List,
                        ),
                        Err(error) => vec![self.refused(&command, &error)],
                    }
                }
                Ok(Action::Runtime {
                    plugin,
                    request,
                    completion,
                }) => {
                    if !self.start(command, plugin, request, completion, cx).await {
                        return;
                    }
                    continue;
                }
            };
            if !self.answer(&command, replies).await {
                return;
            }
        }
    }

    fn stale(&self, command: &Command) -> bool {
        command.scoped() && !self.route.current(command.epoch)
    }

    fn refused(&self, command: &Command, error: &str) -> Json {
        refusal(&command.doc, &self.model.borrow().path, error)
    }

    /// Waits for the plugin's running jobs; false once the pane has asked for another listing instead.
    async fn list_turn(&self, command: &Command, plugin: &str, left: &Receiver<()>) -> bool {
        loop {
            let ahead = self.jobs.borrow().ahead(plugin, None);
            let Some(ahead) = ahead else {
                return true;
            };
            let _ = future::or(async { ahead.recv().await }, async { left.recv().await }).await;
            if self.stale(command) {
                return false;
            }
        }
    }

    /// Runs one operation on its own task, behind the same plugin's earlier ones. False once the pane has gone.
    async fn start(
        &self,
        command: Command,
        plugin: String,
        request: Json,
        completion: Completion,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let ready = cx
            .update(|_, cx| enabled(self.host.read(cx), &plugin).is_some())
            .unwrap_or(false);
        if !ready {
            let error = self.refused(&command, UNAVAILABLE);
            return self.answer(&command, vec![error]).await;
        }
        let id = match &completion {
            Completion::Transfer(transfer) => {
                if !self.send(&command, vec![transfer.started()]).await {
                    return false;
                }
                transfer.id
            }
            _ => next_id(),
        };
        let halted = self.jobs.borrow_mut().add(id, &plugin);
        let place = self.clone();
        cx.spawn(async move |cx| {
            let answer = place.turn(id, &plugin, request, &halted, cx).await;
            let cancelled = place.jobs.borrow_mut().end(id);
            let replies = match (answer, completion) {
                (Ok(message), completion) => {
                    let mut model = place.model.borrow_mut();
                    model.complete(&command.doc, &message, completion)
                }
                (Err(_), Completion::Transfer(transfer)) if cancelled => vec![transfer.cancelled()],
                (Err(error), Completion::Transfer(transfer)) => transfer.failed(&error),
                (Err(error), _) => vec![place.refused(&command, &error)],
            };
            place.answer(&command, replies).await;
        })
        .detach();
        true
    }

    async fn turn(
        &self,
        id: u64,
        plugin: &str,
        request: Json,
        halted: &Receiver<()>,
        cx: &mut AsyncWindowContext,
    ) -> Result<Json, String> {
        loop {
            let ahead = self.jobs.borrow().ahead(plugin, Some(id));
            let Some(ahead) = ahead.filter(|_| !halted.is_closed()) else {
                break;
            };
            let _ = future::or(async { ahead.recv().await }, async { halted.recv().await }).await;
        }
        // A pane that closed while its job waited has nobody left to ask for it.
        if self.output.is_closed() || !self.jobs.borrow_mut().ask(id) {
            return Err(UNAVAILABLE.into());
        }
        self.ask(plugin, request, cx).await
    }

    /// Stops the plugin for a transfer it is running; one still waiting its turn ends unasked.
    fn cancel(&self, id: u64, cx: &mut AsyncWindowContext) {
        let Some(plugin) = self.jobs.borrow_mut().cancel(id) else {
            return;
        };
        let sent = cx.update(|_, cx| {
            self.host.update(cx, |host, cx| {
                host.request_wait(&plugin, object(&[("op", string("cancel"))]), cx)
            })
        });
        let Ok(Some(reply)) = sent else {
            self.jobs.borrow_mut().cancel_answered(id, false);
            return;
        };
        let jobs = self.jobs.clone();
        cx.spawn(async move |_| {
            let stopped = reply.recv().await.is_ok_and(|answer| answer.ok);
            jobs.borrow_mut().cancel_answered(id, stopped);
        })
        .detach();
    }

    async fn ask(
        &self,
        plugin: &str,
        request: Json,
        cx: &mut AsyncWindowContext,
    ) -> Result<Json, String> {
        let sent = cx
            .update(|_, cx| {
                self.host.update(cx, |host, cx| {
                    enabled(host, plugin)?;
                    host.request_wait(plugin, request, cx)
                })
            })
            .ok()
            .flatten()
            .ok_or(UNAVAILABLE)?;
        let response = sent.recv().await.map_err(|_| UNAVAILABLE)?;
        let manifest = cx
            .update(|_, cx| enabled(self.host.read(cx), plugin))
            .ok()
            .flatten()
            .ok_or(UNAVAILABLE)?;
        outcome(response, &manifest.name, || {
            self.shell
                .read_with(cx, |shell, _| {
                    let catalog = &shell.locale.catalog;
                    catalog.tr_args("plugins.error.busy", &[&manifest.name])
                })
                .unwrap_or_default()
        })
    }

    /// Ends `command`: its record is let go, then its replies reach the pane. False once the pane has gone.
    async fn answer(&self, command: &Command, replies: Vec<Json>) -> bool {
        self.route.answered(&command.line);
        self.send(command, replies).await
    }

    async fn send(&self, command: &Command, replies: Vec<Json>) -> bool {
        for reply in replies {
            let envelope = object(&[
                ("t", string("pluginplace")),
                ("epoch", number(command.epoch)),
                ("scoped", Json::Bool(command.scoped())),
                ("line", string(compact(&reply))),
            ]);
            let event = Event::Producer(compact(&envelope));
            if self.output.send(event).await.is_err() {
                return false;
            }
        }
        true
    }
}

/// The plugin's message, or the one sentence that says why there is none: its own words when it gave any.
pub(super) fn outcome(
    response: Response,
    name: &str,
    busy: impl FnOnce() -> String,
) -> Result<Json, String> {
    let refused = text(&response.message, "op") == "error";
    if response.ok && !refused {
        return Ok(response.message);
    }
    let said = if refused {
        text(&response.message, "message")
    } else {
        &response.error
    };
    // The owner names a busy plugin by its id alone, and the plugin's session says it in two words.
    if said == response.plugin || said == "plugin busy" {
        return Err(busy());
    }
    let said: String = said
        .chars()
        .filter(|c| !c.is_control())
        .take(super::limits::TEXT)
        .collect();
    // A plugin that never said hello is named alone, which is no reason either.
    Err(if said.trim().is_empty() || said == name {
        UNAVAILABLE.into()
    } else {
        said
    })
}
