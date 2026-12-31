use crate::backend::{Backend, Event};
use flea::jsondoc::{self, Json};
use flea::ui_logic_plugin_settings::{
    builtin::TAILSCALE,
    wire::{self, Plugin, Reply, Source},
    PluginMark,
};
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Subscription, Task};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) struct Service(Entity<Host>);
impl Global for Service {}

#[derive(Clone)]
pub(crate) struct WireLine(pub String);

pub(crate) struct Closed;

#[derive(Clone, Debug)]
pub(crate) struct Response {
    pub id: u64,
    pub plugin: String,
    pub request: Json,
    pub message: Json,
    pub ok: bool,
    pub code: String,
    pub error: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileIconsReply {
    Ok,
    Busy,
    Failed,
}

pub(crate) struct Host {
    pub plugins: Vec<Plugin>,
    pub answers: HashMap<(String, String), Json>,
    pub(crate) last_file_icons: HashMap<String, (u64, FileIconsReply)>,
    pub(super) marks: Arc<HashMap<String, PluginMark>>,
    pub(super) mark_reads: Vec<Task<()>>,
    pub(crate) tailnet: super::tailnet::Tailnet,
    pub(super) ready: HashSet<String>,
    pub(super) revisions: HashMap<String, u64>,
    pub(super) revision_seq: u64,
    pub(super) startup_done: bool,
    pub(super) initial_list_pending: bool,
    pending: HashMap<u64, (String, Json)>,
    waiters: HashMap<u64, async_channel::Sender<Response>>,
    next: u64,
    backend: Option<Backend>,
    reader: Option<Task<()>>,
    quit: Option<Subscription>,
    restart: restart::Restart,
}
impl EventEmitter<Response> for Host {}
impl EventEmitter<WireLine> for Host {}
impl EventEmitter<Closed> for Host {}

pub(crate) fn service(cx: &mut App) -> Entity<Host> {
    service_seeded(None, cx)
}

pub(super) fn service_seeded(_settings: Option<&Json>, cx: &mut App) -> Entity<Host> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let host = cx.new(|cx| {
        #[cfg(not(test))]
        let mut host = Host::new(cx);
        #[cfg(test)]
        let host = Host::new(cx);
        #[cfg(not(test))]
        host.startup(_settings.cloned(), cx);
        host
    });
    cx.set_global(Service(host.clone()));
    host
}

impl Host {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let mut host = Self {
            plugins: Vec::new(),
            answers: HashMap::new(),
            last_file_icons: HashMap::new(),
            marks: Arc::default(),
            mark_reads: Vec::new(),
            tailnet: Default::default(),
            ready: HashSet::new(),
            revisions: HashMap::new(),
            revision_seq: 0,
            startup_done: true,
            initial_list_pending: false,
            pending: HashMap::new(),
            waiters: HashMap::new(),
            next: 1,
            backend: None,
            reader: None,
            quit: None,
            restart: restart::Restart::default(),
        };
        host.quit = Some(cx.on_app_quit(|host, _| {
            if let Some(backend) = host.backend.take() {
                backend.close_stdin();
            }
            std::future::ready(())
        }));
        host
    }

    fn attach(&mut self, backend: Backend, cx: &mut Context<Self>) {
        let replies = backend.replies.clone();
        self.backend = Some(backend);
        let generation = self.restart.attached();
        // A host started before the startup scan ended drops that scan, so the section asks once itself.
        if self.tailnet.idle() {
            self.wake_tailnet();
        }
        self.reader = Some(cx.spawn(async move |this, cx| {
            while let Ok(event) = replies.recv().await {
                let _ = this.update(cx, |host, cx| host.handle_event(event, generation, cx));
            }
        }));
    }

    pub(super) fn handle_event(&mut self, event: Event, generation: u64, cx: &mut Context<Self>) {
        // A late line from a host that was already replaced is not this host's.
        if !self.restart.is_current(generation) {
            return;
        }
        #[cfg(test)]
        self.restart.note_end(&event);
        match event {
            Event::Plugins(line) => self.receive(&line, cx),
            Event::Failed(_) | Event::Drained => self.failed(cx),
            _ => {}
        }
    }

    #[cfg(test)]
    pub(crate) fn test_attach(&mut self, backend: Backend, cx: &mut Context<Self>) {
        self.attach(backend, cx);
        self.refresh();
    }

    pub fn healthy(&self, plugin: &Plugin) -> bool {
        plugin.enabled
            && plugin.failure.is_none()
            && (plugin.source == Source::Builtin || self.ready.contains(&plugin.manifest.id))
    }

    pub(crate) fn has_pending(&self, plugin: &str) -> bool {
        self.pending.values().any(|(id, _)| id == plugin)
    }

    pub(crate) fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn startup_settled(&self) -> bool {
        self.startup_done
            && !self.initial_list_pending
            && self.pending.is_empty()
            && self.mark_reads.iter().all(Task::is_ready)
    }

    pub(crate) fn is_request_pending(&self, request_id: u64) -> bool {
        self.pending.contains_key(&request_id)
    }

    pub(crate) fn file_icons(&self) -> Arc<flea::ui_logic_plugin_settings::file_icons::FileIcons> {
        let answers = self
            .plugins
            .iter()
            .filter(|p| self.healthy(p) && p.manifest.block("file-icons").is_some())
            .filter_map(|p| {
                self.answers
                    .get(&(p.manifest.id.clone(), "file-icons".into()))
            });
        Arc::new(flea::ui_logic_plugin_settings::file_icons::FileIcons::from_answers(answers))
    }

    pub fn refresh(&self) {
        self.send_line(wire::request_line(0, "list", "", Vec::new()));
    }

    /// Every window asks the Tailnet section again, and no answer still on its way counts.
    pub(crate) fn wake_tailnet(&mut self) {
        self.tailnet.wake(self.next);
    }

    pub fn refresh_on_demand(&mut self, cx: &mut Context<Self>) {
        self.wake_tailnet();
        if self.ensure_started(cx) {
            self.refresh();
        }
    }

    pub fn line(&mut self, line: String, cx: &mut Context<Self>) -> bool {
        line.len() <= flea::plugin_runtime::protocol::MAX_MESSAGE
            && self.ensure_started(cx)
            && self.send_line(line)
    }

    fn send_line(&self, line: String) -> bool {
        self.backend
            .as_ref()
            .is_some_and(|b| b.plugins(line).is_ok())
    }

    pub fn prepare(&mut self, kind: &str, cx: &mut Context<Self>) {
        let wanted: Vec<_> = self
            .plugins
            .iter()
            .filter(|p| {
                p.enabled
                    && p.failure.is_none()
                    && p.source != Source::Builtin
                    && p.manifest.block(kind).is_some()
                    && !self.ready.contains(&p.manifest.id)
                    && !self.pending.values().any(|(id, _)| id == &p.manifest.id)
            })
            .map(|p| p.manifest.id.clone())
            .collect();
        for plugin in wanted {
            self.request(
                &plugin,
                Json::Obj(vec![("op".into(), Json::Str("ready".into()))]),
                cx,
            );
        }
    }

    pub fn request(&mut self, plugin: &str, request: Json, cx: &mut Context<Self>) -> Option<u64> {
        let cancel = request.get("op").and_then(Json::as_str) == Some("cancel");
        if self.pending.len() >= super::limits::PENDING + usize::from(cancel) {
            return None;
        }
        self.next = self.next.checked_add(1)?;
        let id = self.next;
        let line = wire::request_line(id, "runtime", plugin, vec![("request", request.clone())]);
        if !self.line(line, cx) {
            return None;
        }
        self.pending.insert(id, (plugin.into(), request));
        Some(id)
    }

    pub fn request_wait(
        &mut self,
        plugin: &str,
        request: Json,
        cx: &mut Context<Self>,
    ) -> Option<async_channel::Receiver<Response>> {
        let id = self.request(plugin, request, cx)?;
        let (sender, receiver) = async_channel::bounded(1);
        self.waiters.insert(id, sender);
        Some(receiver)
    }

    fn receive(&mut self, line: &str, cx: &mut Context<Self>) {
        cx.emit(WireLine(line.to_owned()));
        if let Ok(Reply::Listing(list)) = wire::parse(line) {
            self.initial_list_pending = false;
            self.plugins = list.plugins;
            let healthy: HashSet<_> = self
                .plugins
                .iter()
                .filter(|p| p.enabled && p.failure.is_none())
                .map(|p| p.manifest.id.clone())
                .collect();
            self.ready.retain(|p| healthy.contains(p));
            self.answers
                .retain(|(plugin, _), _| healthy.contains(plugin));
            self.last_file_icons
                .retain(|plugin, _| healthy.contains(plugin));
            if !healthy.contains(TAILSCALE) {
                self.tailnet.clear(self.next);
            }
            self.load_marks(cx);
            cx.notify();
            return;
        }
        let Ok(doc) = jsondoc::parse(line) else {
            return;
        };
        if doc.get("t").and_then(Json::as_str) == Some("pluginop") {
            self.handle_plugin_op(&doc, cx);
            return;
        }
        if doc.get("t").and_then(Json::as_str) == Some("pluginprogress") {
            let Some(id) = doc.get("id").and_then(Json::as_f64).map(|n| n as u64) else {
                return;
            };
            if let Some((plugin, request)) = self.pending.get(&id) {
                cx.emit(Response {
                    id,
                    plugin: plugin.clone(),
                    request: request.clone(),
                    message: doc.get("message").cloned().unwrap_or(Json::Null),
                    ok: true,
                    code: String::new(),
                    error: String::new(),
                });
            }
            return;
        }
        if self.handle_plugin_event(&doc, cx) {
            return;
        }
        if doc.get("t").and_then(Json::as_str) != Some("pluginruntime") {
            return;
        }
        let Some(id) = doc.get("id").and_then(Json::as_f64).map(|n| n as u64) else {
            return;
        };
        let Some((plugin, request)) = self.pending.remove(&id) else {
            return;
        };
        let ok = doc.get("ok").and_then(Json::as_bool) == Some(true);
        let message = doc.get("message").cloned().unwrap_or(Json::Null);
        let error = doc
            .get("error")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_owned();
        let op = request.get("op").and_then(Json::as_str).unwrap_or("");
        let code = doc.get("code").and_then(Json::as_str);
        if ok {
            let active = self
                .plugins
                .iter()
                .any(|p| p.manifest.id == plugin && p.enabled && p.failure.is_none());
            if active {
                if self.ready.insert(plugin.clone()) {
                    self.bump_revision(&plugin);
                }
                let newest =
                    plugin != TAILSCALE || op != "section" || self.tailnet.heard(id, &message);
                if newest && matches!(op, "section" | "targets" | "file-icons") {
                    self.answers
                        .insert((plugin.clone(), op.into()), message.clone());
                }
                if op == "file-icons" {
                    self.last_file_icons
                        .insert(plugin.clone(), (id, FileIconsReply::Ok));
                }
            }
        // A plugin stopped by a cancel is not broken: the owner starts it again for the next request.
        } else if !matches!(code, Some("busy" | "request" | "operation"))
            && error != "plugin stopped"
        {
            self.ready.remove(&plugin);
            self.answers.retain(|(id, _), _| id != &plugin);
            if plugin == TAILSCALE {
                self.tailnet.clear(id);
            }
            self.last_file_icons.remove(&plugin);
            self.refresh();
        } else if op == "file-icons" {
            let status = if code == Some("busy") {
                FileIconsReply::Busy
            } else {
                self.answers.remove(&(plugin.clone(), op.into()));
                FileIconsReply::Failed
            };
            self.last_file_icons.insert(plugin.clone(), (id, status));
        }
        let code = code.unwrap_or("").to_owned();
        let response = Response {
            id,
            plugin,
            request,
            message,
            ok,
            code,
            error,
        };
        super::emblems::handle_response(&response, cx);
        if let Some(waiter) = self.waiters.remove(&id) {
            let _ = waiter.try_send(response.clone());
        }
        cx.emit(response);
        cx.notify();
    }
}

#[path = "host_events.rs"]
mod events;
#[path = "host_restart.rs"]
pub(super) mod restart;
#[path = "host_startup.rs"]
mod startup;
#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
