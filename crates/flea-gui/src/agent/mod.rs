//! Tier 0 read-only agent state, snapshot/diff/query/wait dispatch, and idle trimming.
pub(crate) mod capabilities;
pub(crate) mod diff;
pub(crate) mod query;
pub(crate) mod redact;
pub(crate) mod snapshot;
mod snapshot_overlays;
pub(crate) mod snapshot_pane;
mod snapshot_surfaces;
pub(crate) mod wait;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod shell_tests;

use crate::{
    ipc::server::AgentRequest,
    state::Shell,
    visual::{number, object},
};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use gpui::{Context, Subscription, Window};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Read,
    Navigate,
    Mutate,
}

impl Tier {
    pub fn code(self) -> u8 {
        match self {
            Self::Read => 0,
            Self::Navigate => 1,
            Self::Mutate => 2,
        }
    }
}

pub struct ParamSpec {
    pub name: &'static str,
    pub kind: &'static str,
    pub required: bool,
}

pub struct ActionSpec {
    pub name: &'static str,
    pub tier: Tier,
    pub confirm_template: Option<&'static str>,
    pub params: &'static [ParamSpec],
}

pub struct SurfaceState {
    pub id: &'static str,
    pub open: bool,
    pub modal: bool,
    pub agent_forbidden: bool,
    pub fields: Json,
    pub actions: &'static [ActionSpec],
}

impl SurfaceState {
    pub fn closed(id: &'static str, actions: &'static [ActionSpec]) -> Self {
        Self {
            id,
            open: false,
            modal: false,
            agent_forbidden: false,
            fields: Json::Obj(Vec::new()),
            actions,
        }
    }
}

/// Per-window agent read state: zero allocations until the first agent request arrives.
#[derive(Default)]
pub(crate) struct AgentState {
    pub revision: u64,
    pub active_clients: Vec<u64>,
    pub tracker: Option<diff::AgentTracker>,
    pub waits: wait::WaitQueue,
    pub observe: Option<Subscription>,
    pub presented_watch: Option<Subscription>,
}

impl AgentState {
    pub fn note_client(&mut self, client_id: u64) {
        if !self.active_clients.contains(&client_id) {
            self.active_clients.push(client_id);
        }
    }

    pub fn disconnect_client(&mut self, client_id: u64) {
        self.waits.cancel_client(client_id);
        if self.waits.is_empty() {
            self.presented_watch = None;
        }
        self.active_clients.retain(|&id| id != client_id);
        if self.active_clients.is_empty() {
            self.trim_idle();
        }
    }

    pub fn trim_idle(&mut self) {
        if let Some(mut tracker) = self.tracker.take() {
            tracker.trim_idle();
        }
        self.active_clients.clear();
        self.active_clients.shrink_to_fit();
        self.waits.trim_idle();
        self.presented_watch = None;
    }

    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn has_pending_waits(&self) -> bool {
        !self.waits.is_empty()
    }
}

pub(crate) fn expect_empty_params(params: Option<&Json>) -> Result<(), rpc::Error> {
    let invalid = params.is_some_and(|params| match params {
        Json::Arr(items) => !items.is_empty(),
        Json::Obj(fields) => !fields.is_empty(),
        _ => true,
    });
    if invalid {
        Err(rpc::Error::new(rpc::INVALID_PARAMS, "Invalid params"))
    } else {
        Ok(())
    }
}

pub(crate) fn hello_payload(role: &str, revision: u64, presented_frame: u64) -> Json {
    object([
        ("protocol", Json::Str("flea-agent".into())),
        ("version", number(1)),
        ("pid", number(std::process::id())),
        ("app_version", Json::Str(env!("CARGO_PKG_VERSION").into())),
        ("role", Json::Str(role.into())),
        ("policy", capabilities::policy_json()),
        ("revision", number(revision)),
        ("presented_frame", number(presented_frame)),
    ])
}

pub(crate) struct SyncMeta {
    pub role: &'static str,
    pub revision: u64,
    pub presented_frame: u64,
}

/// Shared synchronous Tier 0 JSON-RPC dispatcher for browser (`Shell`) and picker (`Picker`).
pub(crate) fn dispatch_tier0_sync(
    meta: SyncMeta,
    method: &str,
    params: Option<&Json>,
    tracker: &mut Option<diff::AgentTracker>,
    collect: impl FnOnce(&snapshot::Options) -> snapshot::Collected,
    run_query: impl FnOnce(&query::Params) -> Json,
) -> Result<Json, rpc::Error> {
    match method {
        "agent.hello" => {
            expect_empty_params(params)?;
            Ok(hello_payload(
                meta.role,
                meta.revision,
                meta.presented_frame,
            ))
        }
        "agent.capabilities" => {
            expect_empty_params(params)?;
            Ok(capabilities::catalog(meta.role))
        }
        "agent.snapshot" => {
            let options = snapshot::Options::parse(params)?;
            let collected = collect(&options);
            tracker
                .get_or_insert_with(diff::AgentTracker::default)
                .record(collected.stored);
            Ok(collected.json)
        }
        "agent.diff" => {
            let diff_params = diff::Params::parse(params)?;
            let options = snapshot::Options {
                surfaces: diff_params.surfaces.clone(),
                include_closed: true,
                row_limit: diff_params.row_limit,
            };
            let collected = collect(&options);
            Ok(tracker
                .get_or_insert_with(diff::AgentTracker::default)
                .diff_since(
                    diff_params.since_revision,
                    collected.stored,
                    diff_params.surfaces.as_deref(),
                    &collected.meta,
                    collected.json,
                ))
        }
        "agent.query" => {
            let query_params = query::Params::parse(params)?;
            Ok(run_query(&query_params))
        }
        "agent.act" => Err(rpc::Error::new(
            rpc::TIER_DISABLED,
            "Tier 1 and Tier 2 actions are disabled in Tier 0 read-only mode",
        )),
        _ => Err(rpc::Error::new(rpc::METHOD_NOT_FOUND, "Method not found")),
    }
}

impl Shell {
    pub(crate) fn follow_agent_revision(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity();
        self.agent.observe = Some(cx.observe_in(&me, window, |shell, _, window, cx| {
            shell.agent_state_changed(window, cx);
        }));
    }

    pub(crate) fn agent_state_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.agent.bump_revision();
        if self.agent.has_pending_waits() {
            let state = snapshot::wait_state(self, window, cx);
            self.agent.waits.wake_matching(&state);
            if !self.agent.has_pending_waits() {
                self.agent.presented_watch = None;
            }
        }
    }

    pub(crate) fn agent_frame_presented(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.agent.has_pending_waits() {
            self.agent.presented_watch = None;
            return;
        }
        let state = snapshot::wait_state(self, window, cx);
        self.agent.waits.wake_matching(&state);
        if !self.agent.has_pending_waits() {
            self.agent.presented_watch = None;
        }
    }

    pub(crate) fn agent_disconnect(&mut self, client_id: u64) {
        self.agent.disconnect_client(client_id);
    }

    pub(crate) fn agent_call(
        &mut self,
        request: AgentRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent.note_client(request.client_id);
        if request.method == "agent.wait" {
            self.handle_agent_wait(request, window, cx);
            return;
        }
        let frame = self
            .presented_frames(window)
            .map_or(0, |frames| frames.presented);
        let meta = SyncMeta {
            role: "browser",
            revision: self.agent.revision,
            presented_frame: frame,
        };
        let mut tracker = self.agent.tracker.take();
        let outcome = dispatch_tier0_sync(
            meta,
            &request.method,
            request.params.as_ref(),
            &mut tracker,
            |options| snapshot::collect(self, window, cx, options),
            |params| query::execute(self, cx, params),
        );
        self.agent.tracker = tracker;
        let _ = request.answer.try_send(outcome);
    }

    fn handle_agent_wait(
        &mut self,
        request: AgentRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = snapshot::wait_state(self, window, cx);
        let Some((id, timeout_ms)) = self.agent.waits.start_wait(request, &state) else {
            return;
        };
        if self.agent.presented_watch.is_none() {
            let weak = cx.entity().downgrade();
            self.agent.presented_watch =
                Some(window.observe_frame_presented(cx, move |window, cx| {
                    let _ = weak.update(cx, |shell, cx| shell.agent_frame_presented(window, cx));
                }));
        }
        let duration = Duration::from_millis(timeout_ms);
        let timer = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = cx.update(|window, cx| {
                this.update(cx, |shell, cx| {
                    let state = snapshot::wait_state(shell, window, cx);
                    shell.agent.waits.expire(id, &state);
                    if !shell.agent.has_pending_waits() {
                        shell.agent.presented_watch = None;
                    }
                })
            });
        });
        self.agent.waits.attach_timer(id, timer);
    }
}
