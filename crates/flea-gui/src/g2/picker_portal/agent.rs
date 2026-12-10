//! Tier 0 read-only agent.hello/capabilities/snapshot/diff/query/wait for fleapicker.
use super::picker::Picker;
use crate::{
    agent::{
        self,
        diff::{SnapshotMeta, StoredSnapshot},
        query,
        redact::{redact_json_secrets, sanitize_text},
        snapshot::{self, Collected, MAX_ROW_LIMIT},
        snapshot_pane::cursor_window_bounds,
        wait::WaitState,
    },
    ipc::server::AgentRequest,
    visual::{number, object},
};
use flea::jsondoc::Json;
use flea::ui_logic_picker_portal as logic;
use gpui::Context;
use std::time::Duration;

impl Picker {
    pub(super) fn follow_agent_revision(&mut self, cx: &mut Context<Self>) {
        self.agent.observe = Some(cx.observe_self(|picker, _| {
            picker.agent.bump_revision();
            if picker.agent.has_pending_waits() {
                let state = picker.agent_wait_state();
                picker.agent.waits.wake_matching(&state);
            }
        }));
    }

    pub(crate) fn agent_disconnect(&mut self, client_id: u64) {
        self.agent.disconnect_client(client_id);
    }

    pub(crate) fn agent_call(&mut self, request: AgentRequest, cx: &mut Context<Self>) {
        self.agent.note_client(request.client_id);
        if request.method == "agent.wait" {
            self.handle_agent_wait(request, cx);
            return;
        }
        let meta = agent::SyncMeta {
            role: "picker",
            revision: self.agent.revision,
            presented_frame: 0,
        };
        let mut tracker = self.agent.tracker.take();
        let outcome = agent::dispatch_tier0_sync(
            meta,
            &request.method,
            request.params.as_ref(),
            &mut tracker,
            |options| self.collect_agent_snapshot(options),
            |params| self.execute_agent_query(params),
        );
        self.agent.tracker = tracker;
        let _ = request.answer.try_send(outcome);
    }

    fn handle_agent_wait(&mut self, request: AgentRequest, cx: &mut Context<Self>) {
        let state = self.agent_wait_state();
        let Some((id, timeout_ms)) = self.agent.waits.start_wait(request, &state) else {
            return;
        };
        let duration = Duration::from_millis(timeout_ms);
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |picker, _| {
                let state = picker.agent_wait_state();
                picker.agent.waits.expire(id, &state);
            });
        });
        self.agent.waits.attach_timer(id, timer);
    }

    fn agent_wait_state(&self) -> WaitState {
        let busy =
            self.listing.state == "loading" || self.mark_request > 0 || self.save_request > 0;
        WaitState {
            revision: self.agent.revision,
            listing_id: 0,
            presented_frame: 0,
            pending_requests: usize::from(busy),
            listing_busy: self.listing.state == "loading",
            path: self.listing.location.clone(),
            open_surfaces: vec!["picker"],
        }
    }

    fn collect_agent_snapshot(&self, options: &snapshot::Options) -> Collected {
        let listing = &self.listing;
        let state = self.accept_state();
        let cap = options.row_limit.min(MAX_ROW_LIMIT);
        let (start, end) =
            cursor_window_bounds(listing.names.len(), listing.held, listing.cursor, cap);
        let rows: Vec<Json> = listing.names[start..end]
            .iter()
            .enumerate()
            .map(|(offset, name)| {
                let idx = listing.held + start + offset;
                object([
                    ("idx", number(idx)),
                    ("name", Json::Str(sanitize_text(name))),
                    ("cursor", Json::Bool(idx == listing.cursor)),
                ])
            })
            .collect();
        let marks: Vec<Json> = self
            .marks
            .iter()
            .take(MAX_ROW_LIMIT)
            .map(|mark| {
                object([
                    ("path", Json::Str(sanitize_text(&mark.path))),
                    ("bytes", number(mark.bytes)),
                ])
            })
            .collect();
        let fields = redact_json_secrets(object([
            ("path", Json::Str(sanitize_text(&listing.location))),
            ("total", number(listing.total)),
            ("cursor", number(listing.cursor)),
            ("state", Json::Str(listing.state.into())),
            ("can_accept", Json::Bool(logic::can_accept(&state))),
            ("save_ready", Json::Bool(state.save_ready())),
            ("collision", Json::Bool(state.save_collision())),
            ("save_name", Json::Str(sanitize_text(&listing.save_name))),
            ("save_error", Json::Str(sanitize_text(&self.save_error))),
            ("title", Json::Str(sanitize_text(&self.labels.title))),
            ("app", Json::Str(sanitize_text(&self.req.app))),
            ("marks_total", number(self.marks.len())),
            ("marks", Json::Arr(marks)),
            (
                "viewport",
                object([
                    ("start", number(listing.held)),
                    ("held_count", number(listing.names.len())),
                    ("count", number(rows.len())),
                    ("rows", Json::Arr(rows)),
                ]),
            ),
        ]));
        let surface = object([
            ("id", Json::Str("picker".into())),
            ("open", Json::Bool(true)),
            ("fields", fields),
        ]);
        let entries = vec![("picker".to_owned(), surface.clone())];
        let idle = listing.state != "loading" && self.mark_request == 0 && self.save_request == 0;
        let meta = SnapshotMeta {
            revision: self.agent.revision,
            listing_id: 0,
            presented_frame: 0,
            idle,
        };
        let stored = StoredSnapshot::from_parts(meta.revision, entries, Vec::new());
        let include = options
            .surfaces
            .as_ref()
            .is_none_or(|want| want.iter().any(|name| name == "picker"));
        let surfaces = if include { vec![surface] } else { Vec::new() };
        let json = object([
            ("revision", number(meta.revision)),
            ("listing_id", number(0)),
            ("presented_frame", number(0)),
            ("idle", Json::Bool(idle)),
            ("modal_blocking", Json::Bool(false)),
            ("surfaces", Json::Arr(surfaces)),
            ("closed_surfaces", Json::Arr(Vec::new())),
            ("untrusted_content", Json::Bool(true)),
        ]);
        Collected { meta, stored, json }
    }

    fn execute_agent_query(&self, params: &query::Params) -> Json {
        let include = params
            .surface
            .as_deref()
            .is_none_or(|target| target == "picker");
        let mut matches = Vec::new();
        if include {
            for (offset, raw_name) in self.listing.names.iter().enumerate() {
                let name = sanitize_text(raw_name);
                if !query::matches_query(&name, params.text.as_deref()) {
                    continue;
                }
                matches.push(object([
                    ("surface", Json::Str("picker".into())),
                    ("kind", Json::Str("row".into())),
                    ("idx", number(self.listing.held + offset)),
                    ("name", Json::Str(name)),
                ]));
            }
        }
        query::paginate(self.agent.revision, matches, params.from, params.limit)
    }
}
