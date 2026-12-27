//! Tier 0 read-only agent.hello/capabilities/snapshot/diff/query/wait for fleapicker.
use super::picker::Picker;
use crate::{
    agent::{
        self,
        diff::{SnapshotMeta, StoredSnapshot},
        query,
        redact::{redact_json_secrets, sanitize_text},
        snapshot::{Collected, MAX_ROW_LIMIT},
        snapshot_pane::cursor_window_bounds,
        wait::WaitState,
    },
    ipc::server::AgentRequest,
    visual::{number, object},
};
use flea::jsondoc::Json;
use gpui::{Context, Window};
use std::time::Duration;

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;

impl Picker {
    pub(super) fn follow_agent_revision(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity();
        self.agent.observe = Some(cx.observe_in(&me, window, |picker, _, window, cx| {
            picker.agent.bump_revision();
            picker.check_agent_waits(window, cx);
        }));
    }

    fn check_agent_waits(&mut self, window: &Window, _: &mut Context<Self>) {
        if self.agent.has_pending_waits() {
            let state = self.agent_wait_state(window);
            self.agent.wake_waits(&state);
        }
    }

    pub(super) fn agent_call(
        &mut self,
        request: AgentRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent.note_client(request.client_id);
        match request.method.as_str() {
            "agent.wait" => self.handle_agent_wait(request, window, cx),
            _ => self.handle_agent_read(request, window, cx),
        }
    }

    fn handle_agent_read(
        &mut self,
        request: AgentRequest,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let frame = presented_frame(window);
        let mut meta = agent::SyncMeta {
            role: "picker",
            revision: self.agent.revision,
            presented_frame: frame,
        };
        let mut tracker = self.agent.tracker.take();
        let outcome = agent::dispatch_tier0_sync(
            &mut meta,
            &request.method,
            request.params.as_ref(),
            &mut tracker,
            || self.collect_agent_snapshot(frame),
            |params| self.execute_agent_query(params),
        );
        self.agent.tracker = tracker;
        if self.agent.revision != meta.revision {
            self.agent.revision = meta.revision;
            self.check_agent_waits(window, cx);
        }
        let _ = request.answer.try_send(outcome);
    }

    fn handle_agent_wait(
        &mut self,
        request: AgentRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.agent_wait_state(window);
        let Some((id, timeout_ms)) = self.agent.waits.start_wait(request, &state) else {
            return;
        };
        self.agent
            .watch_presentation(window, cx, Self::check_agent_waits);
        let duration = Duration::from_millis(timeout_ms);
        let timer = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update_in(cx, |picker, window, _| {
                let state = picker.agent_wait_state(window);
                picker.agent.expire_wait(id, &state);
            });
        });
        self.agent.waits.attach_timer(id, timer);
    }

    fn agent_busy(&self) -> bool {
        self.listing.state == "loading"
            || self.mark_request != 0
            || self.review_request != 0
            || self.save_request != 0
    }

    fn agent_wait_state(&self, window: &Window) -> WaitState {
        WaitState {
            revision: self.agent.revision,
            listing_id: 0,
            presented_frame: presented_frame(window),
            pending_requests: usize::from(self.agent_busy()),
            listing_busy: self.listing.state == "loading",
            path: self.listing.location.clone(),
            open_surfaces: vec!["picker"],
        }
    }

    fn collect_agent_snapshot(&self, presented_frame: u64) -> Collected {
        let listing = &self.listing;
        let state = self.accept_state();
        let cursor = listing.indices.as_ref().map_or_else(
            || listing.cursor.saturating_sub(listing.held),
            |rows| rows.partition_point(|&index| index < listing.cursor),
        );
        let (start, end) = cursor_window_bounds(listing.names.len(), 0, cursor, MAX_ROW_LIMIT);
        let rows: Vec<Json> = listing.names[start..end]
            .iter()
            .enumerate()
            .map(|(offset, name)| {
                let idx = listing.index_at(start + offset);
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
            ("can_accept", Json::Bool(self.can_accept())),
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
            ("modal", Json::Bool(false)),
            ("agent_forbidden", Json::Bool(false)),
            ("fields", fields),
        ]);
        let entries = vec![("picker".to_owned(), surface)];
        let meta = SnapshotMeta {
            revision: self.agent.revision,
            listing_id: 0,
            presented_frame,
            idle: !self.agent_busy(),
        };
        let stored = StoredSnapshot::from_parts(&meta, entries, Vec::new());
        Collected {
            meta,
            stored,
            modal_blocking: false,
        }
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
                let idx = self.listing.index_at(offset);
                matches.push(object([
                    ("surface", Json::Str("picker".into())),
                    ("kind", Json::Str("row".into())),
                    ("idx", number(idx)),
                    ("cursor", Json::Bool(idx == self.listing.cursor)),
                    ("name", Json::Str(name)),
                ]));
            }
        }
        query::paginate(self.agent.revision, matches, params.from, params.limit)
    }
}

fn presented_frame(window: &Window) -> u64 {
    window
        .presented_frames()
        .map_or(0, |frames| frames.presented)
}
