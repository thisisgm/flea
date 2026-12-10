//! Bounded incremental snapshot diff ring with idle trimming.
use crate::visual::{number, object};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::{self, Json};
use std::collections::VecDeque;

pub const MAX_RING_ENTRIES: usize = 16;
pub const MAX_RING_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug)]
pub struct SnapshotMeta {
    pub revision: u64,
    pub listing_id: usize,
    pub presented_frame: u64,
    pub idle: bool,
}

#[derive(Clone, Debug)]
pub struct StoredSnapshot {
    pub revision: u64,
    pub bytes: usize,
    pub surfaces: Vec<(String, Json)>,
    pub closed_surfaces: Vec<String>,
}

impl StoredSnapshot {
    pub fn from_parts(
        revision: u64,
        surfaces: Vec<(String, Json)>,
        closed_surfaces: Vec<String>,
    ) -> Self {
        let mut bytes = 0usize;
        for (id, value) in &surfaces {
            bytes = bytes.saturating_add(id.len());
            bytes = bytes.saturating_add(jsondoc::render_compact(value).len());
        }
        for id in &closed_surfaces {
            bytes = bytes.saturating_add(id.len());
        }
        Self {
            revision,
            bytes,
            surfaces,
            closed_surfaces,
        }
    }
}

#[derive(Debug)]
pub struct Params {
    pub since_revision: u64,
    pub surfaces: Option<Vec<String>>,
    pub row_limit: usize,
}

impl Params {
    // Sample input: {"since_revision":4,"surfaces":["pane.0"],"row_limit":50}
    pub fn parse(params: Option<&Json>) -> Result<Self, rpc::Error> {
        let invalid = |msg: &str| rpc::Error::new(rpc::INVALID_PARAMS, msg);
        let Some(Json::Obj(fields)) = params else {
            return Err(invalid("agent.diff requires an object with since_revision"));
        };
        let mut since_revision = None;
        let mut surfaces = None;
        let mut row_limit = super::snapshot::DEFAULT_ROW_LIMIT;
        for (key, value) in fields {
            match key.as_str() {
                "since_revision" => {
                    since_revision =
                        Some(parse_u64(value).ok_or_else(|| {
                            invalid("since_revision must be a non-negative integer")
                        })?);
                }
                "surfaces" => {
                    surfaces = Some(super::snapshot::parse_string_list(value)?);
                }
                "row_limit" => {
                    row_limit = super::snapshot::parse_row_limit(value)?;
                }
                _ => return Err(invalid("Unknown parameter for agent.diff")),
            }
        }
        let since_revision =
            since_revision.ok_or_else(|| invalid("agent.diff requires since_revision"))?;
        Ok(Self {
            since_revision,
            surfaces,
            row_limit,
        })
    }
}

// Sample input: Json::Num("42") -> Some(42); Json::Num("-1") -> None.
pub(crate) fn parse_u64(value: &Json) -> Option<u64> {
    let Json::Num(text) = value else {
        return None;
    };
    text.parse::<u64>().ok()
}

#[derive(Default)]
pub struct AgentTracker {
    ring: VecDeque<StoredSnapshot>,
    retained_bytes: usize,
}

impl AgentTracker {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.ring.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    #[cfg(test)]
    pub fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }

    #[cfg(test)]
    pub fn capacity(&self) -> usize {
        self.ring.capacity()
    }

    pub fn record(&mut self, snapshot: StoredSnapshot) {
        if let Some(last) = self.ring.back_mut() {
            if last.revision == snapshot.revision {
                self.retained_bytes = self.retained_bytes.saturating_sub(last.bytes);
                if snapshot.bytes > MAX_RING_BYTES {
                    self.ring.pop_back();
                    self.trim_bounds();
                    return;
                }
                self.retained_bytes = self.retained_bytes.saturating_add(snapshot.bytes);
                *last = snapshot;
                self.trim_bounds();
                return;
            }
        }
        if snapshot.bytes > MAX_RING_BYTES {
            self.ring.clear();
            self.retained_bytes = 0;
            return;
        }
        self.retained_bytes = self.retained_bytes.saturating_add(snapshot.bytes);
        self.ring.push_back(snapshot);
        self.trim_bounds();
    }

    fn trim_bounds(&mut self) {
        while self.ring.len() > MAX_RING_ENTRIES || self.retained_bytes > MAX_RING_BYTES {
            let Some(evicted) = self.ring.pop_front() else {
                self.retained_bytes = 0;
                break;
            };
            self.retained_bytes = self.retained_bytes.saturating_sub(evicted.bytes);
        }
    }

    pub fn trim_idle(&mut self) {
        self.ring.clear();
        self.ring.shrink_to_fit();
        self.retained_bytes = 0;
    }

    pub fn diff_since(
        &mut self,
        since_revision: u64,
        current: StoredSnapshot,
        filter: Option<&[String]>,
        meta: &SnapshotMeta,
        full_snapshot: Json,
    ) -> Json {
        let base = self
            .ring
            .iter()
            .rev()
            .find(|entry| entry.revision == since_revision)
            .cloned();
        let reply = match base {
            None => object([
                ("full", Json::Bool(true)),
                ("resync", Json::Bool(true)),
                ("reason", Json::Str("base_evicted_or_unknown".into())),
                ("base_revision", number(since_revision)),
                ("revision", number(meta.revision)),
                ("listing_id", number(meta.listing_id)),
                ("presented_frame", number(meta.presented_frame)),
                ("idle", Json::Bool(meta.idle)),
                ("snapshot", full_snapshot),
                ("untrusted_content", Json::Bool(true)),
            ]),
            Some(base) => compute_delta(&base, &current, filter, meta),
        };
        self.record(current);
        reply
    }
}

fn surface_allowed(id: &str, filter: Option<&[String]>) -> bool {
    filter.is_none_or(|allowed| allowed.iter().any(|name| name == id))
}

fn compute_delta(
    base: &StoredSnapshot,
    current: &StoredSnapshot,
    filter: Option<&[String]>,
    meta: &SnapshotMeta,
) -> Json {
    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut removed = Vec::new();

    for (id, value) in &current.surfaces {
        if !surface_allowed(id, filter) {
            continue;
        }
        match base.surfaces.iter().find(|(old_id, _)| old_id == id) {
            None => added.push(value.clone()),
            Some((_, old_value)) if old_value != value => {
                updated.push(surface_delta(id, old_value, value));
            }
            Some(_) => {}
        }
    }
    for (old_id, _) in &base.surfaces {
        if !surface_allowed(old_id, filter) {
            continue;
        }
        if !current.surfaces.iter().any(|(id, _)| id == old_id) {
            removed.push(Json::Str(old_id.clone()));
        }
    }
    let closed_changed = base.closed_surfaces != current.closed_surfaces;
    object([
        ("full", Json::Bool(false)),
        ("resync", Json::Bool(false)),
        ("base_revision", number(base.revision)),
        ("revision", number(meta.revision)),
        ("listing_id", number(meta.listing_id)),
        ("presented_frame", number(meta.presented_frame)),
        ("idle", Json::Bool(meta.idle)),
        ("added", Json::Arr(added)),
        ("updated", Json::Arr(updated)),
        ("removed", Json::Arr(removed)),
        ("closed_surfaces_changed", Json::Bool(closed_changed)),
        ("untrusted_content", Json::Bool(true)),
    ])
}

fn surface_delta(id: &str, old_surface: &Json, new_surface: &Json) -> Json {
    let old_fields = old_surface
        .get("fields")
        .and_then(Json::as_object)
        .unwrap_or(&[]);
    let new_fields = new_surface
        .get("fields")
        .and_then(Json::as_object)
        .unwrap_or(&[]);
    let mut changes = Vec::new();
    let mut removed_fields = Vec::new();
    for (key, new_val) in new_fields {
        let old_val = old_fields.iter().find(|(k, _)| k == key).map(|(_, v)| v);
        if old_val != Some(new_val) {
            changes.push((key.clone(), new_val.clone()));
        }
    }
    for (key, _) in old_fields {
        if !new_fields.iter().any(|(k, _)| k == key) {
            removed_fields.push(Json::Str(key.clone()));
        }
    }
    let mut out = vec![
        ("id".into(), Json::Str(id.into())),
        ("changes".into(), Json::Obj(changes)),
    ];
    if !removed_fields.is_empty() {
        out.push(("removed_fields".into(), Json::Arr(removed_fields)));
    }
    if old_surface.get("modal") != new_surface.get("modal") {
        if let Some(modal) = new_surface.get("modal").cloned() {
            out.push(("modal".into(), modal));
        }
    }
    Json::Obj(out)
}
