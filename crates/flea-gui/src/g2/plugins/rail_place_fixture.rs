//! Real GPUI surfaces with the repository example running through Runtime and Host.
use super::place_model::*;
use crate::{
    backend::{Backend, Event},
    state::Shell,
};
use flea::{
    jsondoc::{self, Json},
    plugin_runtime::{Config, Runtime},
    ui_logic_plugin_settings::{
        manifest,
        wire::{self, Plugin, Source},
    },
};
use gpui::{AnyView, Entity, TestAppContext, VisualTestContext};
use std::{path::PathBuf, time::Duration};

#[allow(dead_code)]
#[path = "../../../../../src/clip/format.rs"]
mod clipboard_format;

pub(super) struct Fixture {
    pub plugin: Plugin,
    pub runtime: Runtime,
    pub calls: Vec<Json>,
    pub pane_calls: Vec<Json>,
    pub read_only: bool,
    pub include_builtins: bool,
    /// Operations the plugin has not answered yet, and the requests held for them.
    pub hold: &'static [&'static str],
    pub held: Vec<Json>,
    incoming: async_channel::Sender<Event>,
    requests: Box<dyn FnMut() -> Option<String>>,
    pane_incoming: async_channel::Sender<Event>,
    pane_requests: Box<dyn FnMut() -> Option<String>>,
    clipboard: (String, Vec<String>),
    // The clipboard's own name for that copy, new for each publish as the backend mints it.
    token: String,
}
impl Fixture {
    pub fn open<'a>(
        kind: &str,
        cx: &'a mut TestAppContext,
    ) -> (Self, Entity<Shell>, &'a mut VisualTestContext) {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/plugins")
            .join(kind)
            .canonicalize()
            .unwrap();
        let manifest = manifest::parse(
            &std::fs::read_to_string(folder.join("manifest.json")).unwrap(),
            false,
        )
        .unwrap();
        let runtime = Runtime::new(Config {
            identity: String::new(),
            revision: String::new(),
            startup_lock: None,
            on_event: None,
            folder: folder.clone(),
            manifest: manifest.clone(),
            hello: object(&[
                ("op", string("hello")),
                ("protocolVersion", number(1)),
                ("language", string("en")),
                ("settings", Json::Obj(Vec::new())),
            ]),
            ready_timeout: Duration::from_secs(2),
            request_timeout: Duration::from_secs(2),
            idle_timeout: Duration::from_secs(30),
        });
        // As the backend lists it: the mark's absolute path, only when the file is there.
        let mark_path = Some(folder.join(&manifest.mark))
            .filter(|path| !manifest.mark.is_empty() && path.is_file())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let plugin = Plugin {
            identity: String::new(),
            manifest,
            source: Source::Folder(folder.to_string_lossy().into()),
            enabled: true,
            failure: None,
            mark_path,
            settings: Vec::new(),
            shelf: None,
        };
        let (plugin_backend, requests) = Backend::test_lines();
        let incoming = plugin_backend.test_output();
        let (backend, pane_requests) = Backend::test_lines();
        let pane_incoming = backend.test_output();
        let pane_replies = backend.replies.clone();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let mut shell = crate::state::tests::shell_with(backend, cx);
            window.focus(&shell.focus, cx);
            shell.panes[0].as_mut().unwrap().reader =
                Some(cx.spawn_in(window, async move |this, cx| {
                    while let Ok(event) = pane_replies.recv().await {
                        if let Event::Producer(line) = &event
                            && let Ok(envelope) = jsondoc::parse(line)
                        {
                            let response = text(&envelope, "line");
                            if text(&envelope, "t") == "pluginplace"
                                && jsondoc::parse(response).is_ok_and(|r| text(&r, "t") == "error")
                            {
                                println!("TRACE plugin place refusal wire: {response}");
                            }
                        }
                        let _ = cx.update(|window, cx| {
                            this.update(cx, |shell, cx| shell.receive(0, event, window, cx))
                        });
                    }
                }));
            let rail = crate::window::rail::mount(
                shell.locale.catalog.clone(),
                &shell.launch.settings.data,
                0,
                cx,
            );
            shell.slots.rail = Some(AnyView::from(rail.host.clone()));
            shell.rail = Some(rail);
            shell.observe_operations(window, cx);
            shell.follow_plugins(window, cx);
            shell
                .plugins
                .host
                .as_ref()
                .unwrap()
                .update(cx, |host, cx| host.test_attach(plugin_backend, cx));
            shell
        });
        let mut fixture = Self {
            plugin,
            runtime,
            calls: Vec::new(),
            pane_calls: Vec::new(),
            read_only: false,
            include_builtins: false,
            hold: &[],
            held: Vec::new(),
            incoming,
            requests: Box::new(requests),
            pane_incoming,
            pane_requests: Box::new(pane_requests),
            clipboard: ("none".into(), Vec::new()),
            token: String::new(),
        };
        fixture.pump(cx);
        frame(cx);
        (fixture, shell, cx)
    }
    pub fn publish(&self) {
        let mut plugins = vec![self.plugin.clone()];
        if self.include_builtins {
            plugins.extend(
                flea::ui_logic_plugin_settings::builtin::manifests()
                    .into_iter()
                    .map(|(manifest, enabled)| Plugin {
                        manifest,
                        enabled,
                        source: Source::Builtin,
                        failure: None,
                        identity: String::new(),
                        mark_path: String::new(),
                        settings: Vec::new(),
                        shelf: None,
                    }),
            );
        }
        let line = wire::listing_line(&wire::Listing { id: 0, plugins });
        self.incoming.try_send(Event::Plugins(line)).unwrap();
    }
    pub fn pump(&mut self, cx: &mut VisualTestContext) {
        for _ in 0..16 {
            cx.run_until_parked();
            let mut work = false;
            while let Some(line) = (self.pane_requests)() {
                work = true;
                let doc = jsondoc::parse(&line).unwrap();
                self.pane_calls.push(doc.clone());
                use clipboard_format as format;
                let reply = match text(&doc, "c") {
                    "clipSet" => {
                        let paths: Vec<String> = doc
                            .get("paths")
                            .unwrap()
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|p| p.as_str().unwrap().into())
                            .collect();
                        let result = format::check_selection(text(&doc, "op"), &paths);
                        if result.is_ok() {
                            let bytes = format::build_gnome(text(&doc, "op"), &paths);
                            let (op, paths, skipped) = format::parse_gnome(&bytes).unwrap();
                            assert_eq!(skipped, 0);
                            self.clipboard = (op, paths);
                            self.token = format!("own-{}", self.pane_calls.len());
                        }
                        format!(
                            r#"{{"t":"clip","op":"set","ok":{},"token":"{}","error":{}}}"#,
                            result.is_ok(),
                            self.token,
                            wire::compact(&string(result.err().unwrap_or_default()))
                        )
                    }
                    "clipGet" | "clipWatch" => format!(
                        r#"{{"t":"clip","op":"{}","ok":true,"clip":{},"paths":{},"token":"{}"}}"#,
                        if text(&doc, "c") == "clipGet" {
                            "get"
                        } else {
                            "changed"
                        },
                        wire::compact(&string(&self.clipboard.0)),
                        wire::compact(&Json::Arr(self.clipboard.1.iter().map(string).collect())),
                        self.token
                    ),
                    "clipClear" => {
                        self.clipboard = ("none".into(), Vec::new());
                        self.token.clear();
                        r#"{"t":"clip","op":"clear","ok":true}"#.into()
                    }
                    _ => continue,
                };
                self.pane_incoming
                    .try_send(Backend::test_reply_line(&reply))
                    .unwrap();
                if text(&doc, "c") == "clipSet" {
                    let changed = format!(
                        r#"{{"t":"clip","op":"changed","clip":{},"paths":{},"token":"{}"}}"#,
                        wire::compact(&string(&self.clipboard.0)),
                        wire::compact(&Json::Arr(self.clipboard.1.iter().map(string).collect())),
                        self.token
                    );
                    self.pane_incoming
                        .try_send(Backend::test_reply_line(&changed))
                        .unwrap();
                }
            }
            while let Some(line) = (self.requests)() {
                work = true;
                let doc = jsondoc::parse(&line).unwrap();
                match text(&doc, "op") {
                    "list" => self.publish(),
                    "runtime" => {
                        let request = doc.get("request").unwrap();
                        self.calls.push(request.clone());
                        if self.hold.contains(&text(request, "op")) {
                            self.held.push(doc.clone());
                            continue;
                        }
                        let result = if text(request, "op") == "ready" {
                            self.runtime
                                .ensure_ready()
                                .map(|_| object(&[("op", string("ready"))]))
                        } else if self.read_only && matches!(text(request, "op"), "copy" | "move") {
                            Ok(object(&[
                                ("op", string("error")),
                                (
                                    "message",
                                    string("This operation is unavailable in a plugin place."),
                                ),
                            ]))
                        } else {
                            self.runtime.request(request.clone()).map(|r| r.message)
                        };
                        let ok = result.is_ok();
                        let message = result.unwrap_or_else(|error| {
                            object(&[("op", string("error")), ("message", string(error))])
                        });
                        let reply = object(&[
                            ("t", string("pluginruntime")),
                            ("id", number(num(&doc, "id"))),
                            ("plugin", string(&self.plugin.manifest.id)),
                            ("ok", Json::Bool(ok)),
                            ("message", message),
                        ]);
                        self.incoming
                            .try_send(Event::Plugins(wire::compact(&reply)))
                            .unwrap();
                    }
                    _ => panic!("unexpected fixture request: {line}"),
                }
            }
            if !work {
                break;
            }
        }
        cx.run_until_parked();
    }
    /// Answers the oldest held request as the owner does: a refusal carries its sentence twice.
    pub fn answer_held(&mut self, code: &str, message: Json, error: &str) {
        let asked = self.held.remove(0);
        let reply = object(&[
            ("t", string("pluginruntime")),
            ("id", number(num(&asked, "id"))),
            ("plugin", string(&self.plugin.manifest.id)),
            ("ok", Json::Bool(code.is_empty())),
            ("message", message),
            ("code", string(code)),
            ("error", string(error)),
        ]);
        self.incoming
            .try_send(Event::Plugins(wire::compact(&reply)))
            .unwrap();
    }
    pub fn count(&self, op: &str) -> usize {
        self.calls.iter().filter(|r| text(r, "op") == op).count()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.runtime.shutdown();
    }
}
pub(super) fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}
pub(super) fn navigate(
    shell: &Entity<Shell>,
    step: crate::window::navigate::Step,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.step(0, step, window, cx).unwrap();
        })
    });
}
/// The footer's receipt, then every refusal it still holds, oldest first: a refusal stays until it is read.
pub(super) fn said(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, Vec<String>) {
    shell.update(cx, |shell, cx| {
        let line = shell.footer(cx).read(cx).message_line();
        let messages = line.read(cx).messages();
        let errors = messages.errors().iter().map(|e| e.text.clone()).collect();
        (messages.notice().into(), errors)
    })
}
