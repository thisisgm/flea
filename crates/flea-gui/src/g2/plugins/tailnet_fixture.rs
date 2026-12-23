//! A production window whose plugin host is this test: it lists the stock built-ins and answers the Tailnet section.
use super::{place_model::*, rail_activation_tests::Mounts};
use crate::{
    backend::{Backend, Event},
    state::Shell,
    window::dispatch::test_shell::{land, open_root_with},
};
use flea::{
    jsondoc::{self, Json},
    protocol::RowFacts,
    ui_logic_plugin_settings::{
        builtin::{self, TAILSCALE},
        wire,
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::rc::Rc;

/// One online Linux machine that takes files, one online Windows machine that does not, and one offline machine.
pub(crate) const MACHINES: &str = r#"{"op":"section","rows":[
{"id":"n1","label":"nas","opens":"sftp://gm@nas.tail.ts.net/","state":"on","glyph":"server"},
{"id":"n2","label":"tower","opens":"smb://tower.tail.ts.net/","state":"on","glyph":"drive"},
{"id":"n3","label":"laptop","opens":"sftp://gm@laptop.tail.ts.net/","state":"off","glyph":"server"}],
"peers":[
{"id":"n1","label":"nas","dns":"nas.tail.ts.net","ip":"100.64.0.7","ip6":"fd7a:115c:a1e0::7","os":"linux","online":true,
"taildropTarget":"nas.tail.ts.net","sftpUri":"sftp://gm@nas.tail.ts.net/","smbUri":"smb://nas.tail.ts.net/","sshTarget":"gm@nas.tail.ts.net"},
{"id":"n2","label":"tower","dns":"tower.tail.ts.net","ip":"100.64.0.8","ip6":"","os":"windows","online":true,
"taildropTarget":"","sftpUri":"sftp://gm@tower.tail.ts.net/","smbUri":"smb://tower.tail.ts.net/","sshTarget":"gm@tower.tail.ts.net"},
{"id":"n3","label":"laptop","dns":"laptop.tail.ts.net","ip":"100.64.0.9","ip6":"","os":"linux","online":false,
"taildropTarget":"","sftpUri":"sftp://gm@laptop.tail.ts.net/","smbUri":"smb://laptop.tail.ts.net/","sshTarget":"gm@laptop.tail.ts.net"}]}"#;

pub(crate) const IDLE: &str = r#"{"op":"section","rows":[],"peers":[],"idle":true}"#;

pub(crate) struct Tailnet {
    pub state: Json,
    pub answer: String,
    /// The section questions asked so far, as request ids.
    pub asked: Vec<u64>,
    /// The optional `opening` machine id sent with each section question.
    pub asked_opening: Vec<Option<String>>,
    /// Leaves section questions unanswered, for a test that answers them itself.
    pub hold: bool,
    pub(super) mounts: Rc<Mounts>,
    incoming: async_channel::Sender<Event>,
    requests: Box<dyn FnMut() -> Option<String>>,
}

impl Tailnet {
    pub fn open<'a>(
        answer: &str,
        cx: &'a mut TestAppContext,
    ) -> (Self, Entity<Shell>, &'a mut VisualTestContext) {
        let settings = r#""view":"list","keys":"default","menu":{"hidden":[]}"#;
        let (shell, cx) = open_root_with(cx, settings, None);
        let files = vec![RowFacts {
            name: "notes.txt".into(),
            ..RowFacts::default()
        }];
        land(&shell, cx, "/files", files, 1);
        let (backend, requests) = Backend::test_lines();
        let incoming = backend.test_output();
        let mounts = Rc::new(Mounts::default());
        cx.update(|window, cx| {
            window.activate_window();
            shell.update(cx, |s, cx| {
                let join = s.rail.as_mut().unwrap();
                join.network = None;
                join.network_runner = mounts.clone();
                s.follow_plugins(window, cx);
                let host = s.plugins.host.clone().unwrap();
                host.update(cx, |host, cx| host.test_attach(backend, cx));
            })
        });
        let mut tailnet = Self {
            state: Json::Null,
            answer: answer.into(),
            asked: Vec::new(),
            asked_opening: Vec::new(),
            hold: false,
            mounts,
            incoming,
            requests: Box::new(requests),
        };
        tailnet.pump(cx);
        super::rail_place_fixture::frame(cx);
        (tailnet, shell, cx)
    }

    /// Answers every request the host has written until it writes no more.
    pub fn pump(&mut self, cx: &mut VisualTestContext) {
        for _ in 0..16 {
            cx.run_until_parked();
            let mut work = false;
            while let Some(line) = (self.requests)() {
                work = true;
                let doc = jsondoc::parse(&line).unwrap();
                match text(&doc, "op") {
                    "list" => self.list(),
                    "runtime" if text(&doc, "plugin") == TAILSCALE => {
                        let req = doc.get("request").unwrap();
                        assert_eq!(text(req, "op"), "section");
                        let id = num(&doc, "id");
                        self.asked.push(id);
                        self.asked_opening.push(
                            req.get("opening")
                                .and_then(Json::as_str)
                                .map(str::to_owned),
                        );
                        if !self.hold {
                            self.reply(id, &self.answer);
                        }
                    }
                    // The stock Dropbox row and providers are other tests' business.
                    _ => {}
                }
            }
            if !work {
                break;
            }
        }
        cx.run_until_parked();
    }

    /// The mount commands started so far.
    pub fn mounting(&self) -> Vec<Vec<String>> {
        self.mounts.started()
    }

    fn list(&self) {
        let plugins = builtin::plugins(&self.state).collect();
        let line = wire::listing_line(&wire::Listing { id: 0, plugins });
        self.send(line);
    }

    pub fn reply(&self, id: u64, answer: &str) {
        let answer = wire::compact(&jsondoc::parse(answer).unwrap());
        self.send(format!(
            r#"{{"t":"pluginruntime","id":{id},"plugin":"{TAILSCALE}","ok":true,"message":{answer}}}"#
        ));
    }

    /// A line from the host process, as a settings or enable change answers.
    pub fn send(&self, line: String) {
        self.incoming.try_send(Event::Plugins(line)).unwrap();
    }

    /// The backend's word that a setting or the switch of `plugin` was saved.
    pub fn saved(&mut self, op: &str, plugin: &str, state: &str, cx: &mut VisualTestContext) {
        self.state = jsondoc::parse(state).unwrap();
        self.send(wire::outcome_line(&wire::Outcome {
            id: 1,
            op: op.into(),
            plugin: plugin.into(),
            error: None,
            version: String::new(),
        }));
        self.pump(cx);
        super::rail_place_fixture::frame(cx);
    }
}
