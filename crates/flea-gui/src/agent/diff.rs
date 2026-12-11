//! Bounded incremental snapshot diff ring with idle trimming.
use super::{
    snapshot::{Collected, Options},
    snapshot_pane::cursor_window_bounds,
};
use crate::visual::{number, object};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::{self, Json};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
};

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
    presented_frame: u64,
    pub bytes: usize,
    pub surfaces: Vec<(String, Json)>,
    pub closed_surfaces: Vec<String>,
}

impl StoredSnapshot {
    pub fn from_parts(
        meta: &SnapshotMeta,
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
            revision: meta.revision,
            presented_frame: meta.presented_frame,
            bytes,
            surfaces,
            closed_surfaces,
        }
    }
    fn content_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.surfaces.len().hash(&mut hasher);
        for (id, value) in &self.surfaces {
            id.hash(&mut hasher);
            jsondoc::render_compact(value).hash(&mut hasher);
        }
        self.closed_surfaces.hash(&mut hasher);
        hasher.finish()
    }

    // Stored surfaces always carry the maximum row window, independent of request options.
    // Sample input: fields.cursor=8, viewport.rows[].idx=[7,8,9], viewport.count=3, row_limit=1.
    pub fn project_surface(&self, id: &str, value: &Json, row_limit: usize) -> Json {
        let mut surface = value.clone();
        if let Some(Json::Obj(fields)) = field_mut(&mut surface, "fields") {
            if id == "window" {
                fields.push(("revision".into(), number(self.revision)));
                fields.push(("presented_frame".into(), number(self.presented_frame)));
            } else if let Some(cursor) = fields
                .iter()
                .find(|(key, _)| key == "cursor")
                .and_then(|(_, value)| parse_u64(value))
            {
                if let Some((_, viewport)) = fields.iter_mut().find(|(key, _)| key == "viewport") {
                    limit_viewport(viewport, cursor as usize, row_limit);
                }
            }
        }
        surface
    }
}

fn field_mut<'a>(object: &'a mut Json, key: &str) -> Option<&'a mut Json> {
    let Json::Obj(fields) = object else {
        return None;
    };
    fields
        .iter_mut()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

// Sample input: fields.cursor=8, viewport.rows[].idx=[7,8,9], viewport.count=3, row_limit=1.
fn limit_viewport(viewport: &mut Json, cursor: usize, row_limit: usize) {
    let Some(Json::Arr(rows)) = field_mut(viewport, "rows") else {
        return;
    };
    if rows.len() <= row_limit {
        return;
    }
    let Some(first) = rows
        .first()
        .and_then(|row| row.get("idx"))
        .and_then(parse_u64)
    else {
        return;
    };
    let (start, end) = cursor_window_bounds(rows.len(), first as usize, cursor, row_limit);
    rows.truncate(end);
    rows.drain(..start);
    let count = rows.len();
    if let Some(field) = field_mut(viewport, "count") {
        *field = number(count);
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
                _ => return Err(invalid(&format!("Unknown parameter for agent.diff: {key}"))),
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
    oversized_revision: Option<(u64, u64)>,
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

    pub fn record(&mut self, snapshot: &mut StoredSnapshot) {
        let oversized_hash = (snapshot.bytes > MAX_RING_BYTES).then(|| snapshot.content_hash());
        if let Some((_, last_hash)) = self
            .oversized_revision
            .filter(|(revision, _)| *revision == snapshot.revision)
        {
            if oversized_hash == Some(last_hash) {
                return;
            }
            snapshot.revision = snapshot.revision.wrapping_add(1);
        } else if let Some(last) = self
            .ring
            .back()
            .filter(|last| last.revision == snapshot.revision)
        {
            if last.surfaces == snapshot.surfaces
                && last.closed_surfaces == snapshot.closed_surfaces
            {
                return;
            }
            snapshot.revision = snapshot.revision.wrapping_add(1);
        }
        if let Some(hash) = oversized_hash {
            self.oversized_revision = Some((snapshot.revision, hash));
            return;
        }
        self.oversized_revision = None;
        self.retained_bytes = self.retained_bytes.saturating_add(snapshot.bytes);
        self.ring.push_back(snapshot.clone());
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
        self.oversized_revision = None;
        self.retained_bytes = 0;
    }

    pub fn diff_since(
        &mut self,
        since_revision: u64,
        current: &mut Collected,
        options: &Options,
    ) -> Json {
        let base = self
            .ring
            .iter()
            .rev()
            .find(|entry| entry.revision == since_revision)
            .cloned();
        self.record(&mut current.stored);
        let meta = &current.meta;
        match base {
            None => object([
                ("full", Json::Bool(true)),
                ("resync", Json::Bool(true)),
                ("reason", Json::Str("base_evicted_or_unknown".into())),
                ("base_revision", number(since_revision)),
                ("revision", number(current.stored.revision)),
                ("listing_id", number(meta.listing_id)),
                ("presented_frame", number(meta.presented_frame)),
                ("idle", Json::Bool(meta.idle)),
                ("snapshot", current.response(options)),
                ("untrusted_content", Json::Bool(true)),
            ]),
            Some(base) => compute_delta(&base, &current.stored, options, meta),
        }
    }
}

fn surface_allowed(id: &str, filter: Option<&[String]>) -> bool {
    filter.is_none_or(|allowed| allowed.iter().any(|name| name == id))
}

fn compute_delta(
    base: &StoredSnapshot,
    current: &StoredSnapshot,
    options: &Options,
    meta: &SnapshotMeta,
) -> Json {
    let filter = options.surfaces.as_deref();
    let mut added = Vec::new();
    let mut updated = Vec::new();
    let mut removed = Vec::new();

    for (id, value) in &current.surfaces {
        if !surface_allowed(id, filter) {
            continue;
        }
        if let Some((_, old_value)) = base.surfaces.iter().find(|(old_id, _)| old_id == id) {
            // Compare the window's structural fields before projecting reply metadata.
            if id == "window" && old_value == value {
                continue;
            }
            let value = current.project_surface(id, value, options.row_limit);
            let old_value = base.project_surface(id, old_value, options.row_limit);
            if old_value != value {
                updated.push(surface_delta(id, &old_value, &value));
            }
        } else {
            added.push(current.project_surface(id, value, options.row_limit));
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
        ("revision", number(current.revision)),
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
    for key in ["modal", "agent_forbidden"] {
        if let Some(value) = new_surface
            .get(key)
            .filter(|value| old_surface.get(key) != Some(*value))
        {
            out.push((key.into(), value.clone()));
        }
    }
    Json::Obj(out)
}
