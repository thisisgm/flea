//! Deterministic predicate wait queue for agent.wait without polling sleeps.
use super::redact::sanitize_text;
use crate::visual::{number, object};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use gpui::Task;
use std::sync::mpsc::SyncSender;

pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
pub const MIN_TIMEOUT_MS: u64 = 10;
pub const MAX_TIMEOUT_MS: u64 = 30_000;
pub const MAX_PENDING_WAITS: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Predicate {
    pub revision_gt: Option<u64>,
    pub presented_frame_gt: Option<u64>,
    pub settled: Option<bool>,
    pub idle: Option<bool>,
    pub listing_settled: Option<bool>,
    pub surface_open: Option<String>,
    pub surface_closed: Option<String>,
    pub path_eq: Option<String>,
}

impl Predicate {
    pub fn is_empty(&self) -> bool {
        self.revision_gt.is_none()
            && self.presented_frame_gt.is_none()
            && self.settled.is_none()
            && self.idle.is_none()
            && self.listing_settled.is_none()
            && self.surface_open.is_none()
            && self.surface_closed.is_none()
            && self.path_eq.is_none()
    }

    pub fn matches(&self, state: &WaitState) -> bool {
        self.revision_gt.is_none_or(|rev| state.revision > rev)
            && self.matches_without_revision(state)
    }

    fn matches_without_revision(&self, state: &WaitState) -> bool {
        if let Some(frame) = self.presented_frame_gt {
            if state.presented_frame <= frame {
                return false;
            }
        }
        let is_idle = state.pending_requests == 0;
        let is_listing_settled = !state.listing_busy;
        if let Some(want_idle) = self.idle {
            if is_idle != want_idle {
                return false;
            }
        }
        if let Some(want_listing) = self.listing_settled {
            if is_listing_settled != want_listing {
                return false;
            }
        }
        if let Some(want_settled) = self.settled {
            let settled = is_idle && is_listing_settled;
            if settled != want_settled {
                return false;
            }
        }
        if let Some(ref surface) = self.surface_open {
            if !state.open_surfaces.iter().any(|&open| open == surface) {
                return false;
            }
        }
        if let Some(ref surface) = self.surface_closed {
            if state.open_surfaces.iter().any(|&open| open == surface) {
                return false;
            }
        }
        if let Some(ref path) = self.path_eq {
            if sanitize_text(&state.path) != sanitize_text(path) {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    pub predicate: Predicate,
    pub timeout_ms: u64,
}

impl Params {
    // Sample input: {"revision_gt":3,"settled":true,"timeout_ms":2000}
    pub fn parse(params: Option<&Json>) -> Result<Self, rpc::Error> {
        let invalid = |msg: &str| rpc::Error::new(rpc::INVALID_PARAMS, msg);
        let Some(Json::Obj(fields)) = params else {
            return Err(invalid("agent.wait requires a params object"));
        };
        let mut predicate = Predicate::default();
        let mut timeout_ms = DEFAULT_TIMEOUT_MS;
        for (key, value) in fields {
            match key.as_str() {
                "revision_gt" => {
                    predicate.revision_gt =
                        Some(super::diff::parse_u64(value).ok_or_else(|| {
                            invalid("revision_gt must be a non-negative integer")
                        })?);
                }
                "presented_frame_gt" => {
                    predicate.presented_frame_gt =
                        Some(super::diff::parse_u64(value).ok_or_else(|| {
                            invalid("presented_frame_gt must be a non-negative integer")
                        })?);
                }
                "settled" => {
                    predicate.settled = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| invalid("settled must be a boolean"))?,
                    );
                }
                "idle" => {
                    predicate.idle = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| invalid("idle must be a boolean"))?,
                    );
                }
                "listing_settled" => {
                    predicate.listing_settled = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| invalid("listing_settled must be a boolean"))?,
                    );
                }
                "surface_open" => {
                    predicate.surface_open = Some(
                        value
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .ok_or_else(|| invalid("surface_open must be a non-empty string"))?,
                    );
                }
                "surface_closed" => {
                    predicate.surface_closed = Some(
                        value
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .ok_or_else(|| invalid("surface_closed must be a non-empty string"))?,
                    );
                }
                "path_eq" => {
                    predicate.path_eq = Some(
                        value
                            .as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| invalid("path_eq must be a string"))?,
                    );
                }
                "timeout_ms" => {
                    let raw = super::diff::parse_u64(value)
                        .ok_or_else(|| invalid("timeout_ms must be a non-negative integer"))?;
                    timeout_ms = raw.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS);
                }
                _ => return Err(invalid(&format!("Unknown parameter for agent.wait: {key}"))),
            }
        }
        if predicate.is_empty() {
            return Err(invalid("agent.wait requires at least one predicate"));
        }
        Ok(Self {
            predicate,
            timeout_ms,
        })
    }
}

/// Extracts bounded wait timeout for socket transport headroom without failing invalid params early.
// Sample input: Some({"revision_gt":1,"timeout_ms":12000}) -> 12000.
pub fn transport_timeout_ms(params: Option<&Json>) -> u64 {
    params
        .and_then(|value| value.get("timeout_ms"))
        .and_then(super::diff::parse_u64)
        .map_or(DEFAULT_TIMEOUT_MS, |ms| {
            ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS)
        })
}

#[derive(Clone, Debug)]
pub struct WaitState {
    pub revision: u64,
    pub listing_id: usize,
    pub presented_frame: u64,
    pub pending_requests: usize,
    pub listing_busy: bool,
    pub path: String,
    pub open_surfaces: Vec<&'static str>,
}

impl WaitState {
    pub fn json(&self) -> Json {
        let idle = self.pending_requests == 0;
        let listing_settled = !self.listing_busy;
        object([
            ("revision", number(self.revision)),
            ("listing_id", number(self.listing_id)),
            ("presented_frame", number(self.presented_frame)),
            ("idle", Json::Bool(idle)),
            ("listing_settled", Json::Bool(listing_settled)),
            ("settled", Json::Bool(idle && listing_settled)),
            ("path", Json::Str(sanitize_text(&self.path))),
        ])
    }
}

pub struct PendingWait {
    pub id: u64,
    pub client_id: u64,
    pub predicate: Predicate,
    pub answer: SyncSender<Result<Json, rpc::Error>>,
    _timer: Option<Task<()>>,
}

#[derive(Default)]
pub struct WaitQueue {
    next_id: u64,
    entries: Vec<PendingWait>,
}

impl WaitQueue {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn watches_revision(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.predicate.revision_gt.is_some())
    }

    pub fn could_match(&self, state: &WaitState) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.predicate.matches_without_revision(state))
    }

    pub fn enqueue(
        &mut self,
        client_id: u64,
        predicate: Predicate,
        answer: SyncSender<Result<Json, rpc::Error>>,
    ) -> Result<u64, (rpc::Error, SyncSender<Result<Json, rpc::Error>>)> {
        if self.entries.len() >= MAX_PENDING_WAITS {
            return Err((
                rpc::Error::new(rpc::OVERLOADED, "Too many pending agent waits"),
                answer,
            ));
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        self.entries.push(PendingWait {
            id,
            client_id,
            predicate,
            answer,
            _timer: None,
        });
        Ok(id)
    }

    pub fn attach_timer(&mut self, id: u64, timer: Task<()>) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry._timer = Some(timer);
        }
    }

    pub fn wake_matching(&mut self, state: &WaitState) {
        let mut remaining = Vec::with_capacity(self.entries.len());
        let mut matched = Vec::new();
        for entry in self.entries.drain(..) {
            if entry.predicate.matches(state) {
                matched.push(entry);
            } else {
                remaining.push(entry);
            }
        }
        self.entries = remaining;
        if !matched.is_empty() {
            let payload = state.json();
            for entry in matched {
                let _ = entry.answer.try_send(Ok(payload.clone()));
            }
        }
    }

    pub fn expire(&mut self, id: u64, state: &WaitState) {
        let Some(pos) = self.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        let entry = self.entries.swap_remove(pos);
        let error = rpc::Error {
            code: rpc::TIMEOUT,
            message: "Wait timed out".into(),
            data: Some(state.json()),
        };
        let _ = entry.answer.try_send(Err(error));
    }

    pub fn cancel_client(&mut self, client_id: u64) {
        self.entries.retain(|entry| entry.client_id != client_id);
    }

    pub fn trim_idle(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    pub fn start_wait(
        &mut self,
        request: crate::ipc::server::AgentRequest,
        state: &WaitState,
    ) -> Option<(u64, u64)> {
        let params = match Params::parse(request.params.as_ref()) {
            Ok(params) => params,
            Err(error) => {
                let _ = request.answer.try_send(Err(error));
                return None;
            }
        };
        if params.predicate.matches(state) {
            let _ = request.answer.try_send(Ok(state.json()));
            return None;
        }
        match self.enqueue(request.client_id, params.predicate, request.answer) {
            Ok(id) => Some((id, params.timeout_ms)),
            Err((error, answer)) => {
                let _ = answer.try_send(Err(error));
                None
            }
        }
    }
}
