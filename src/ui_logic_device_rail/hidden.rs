//! Persistent user-hidden DEVICES rows: stable hide keys, collision disambiguation, matching, and ui.json delta patches.
use super::{Group, Kind, RailEntry};
use crate::jsondoc::Json;
use std::collections::{HashMap, HashSet};

pub const MAX_HIDDEN_DEVICES: usize = 64;
pub const MAX_HIDDEN_ID_BYTES: usize = 256;
pub const MAX_HIDDEN_LABEL_BYTES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HiddenDevice {
    pub id: String,
    pub label: String,
}

/// Minimal volume identity collected before mount-dependent exclusions and display filters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VolumeIdentity {
    pub device: String,
    pub fstype: String,
    pub uuid: String,
    pub partuuid: String,
}

/// Normalizes a filesystem or partition identifier for collision counting and Btrfs deduplication.
pub(super) fn norm_id(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

/// Marks `partuuid_collides` and `uuid_collides` in one linear O(N) pass against all attached volume identities.
pub fn resolve_collisions_with_identities(
    entries: &mut [RailEntry],
    identities: &[VolumeIdentity],
) {
    let mut seen_devices: HashSet<&str> = HashSet::with_capacity(identities.len());
    let mut seen_btrfs_uuids: HashSet<String> = HashSet::new();
    let mut partuuid_counts: HashMap<String, u32> = HashMap::with_capacity(identities.len());
    let mut uuid_counts: HashMap<String, u32> = HashMap::with_capacity(identities.len());

    for identity in identities {
        let device = identity.device.trim();
        if !device.is_empty() && !seen_devices.insert(device) {
            continue;
        }
        let partuuid = norm_id(&identity.partuuid);
        if !partuuid.is_empty() {
            *partuuid_counts.entry(partuuid).or_insert(0) += 1;
        }
        let uuid = norm_id(&identity.uuid);
        if !uuid.is_empty() {
            let count_uuid = !identity.fstype.eq_ignore_ascii_case("btrfs")
                || seen_btrfs_uuids.insert(uuid.clone());
            if count_uuid {
                *uuid_counts.entry(uuid).or_insert(0) += 1;
            }
        }
    }

    let collides = |value: &str, counts: &HashMap<String, u32>| {
        let key = norm_id(value);
        !key.is_empty() && counts.get(&key).copied().unwrap_or(0) > 1
    };
    for entry in entries.iter_mut() {
        let volume = entry.group == Group::Device && entry.kind == Kind::Volume;
        entry.partuuid_collides = volume && collides(&entry.partuuid, &partuuid_counts);
        entry.uuid_collides = volume && collides(&entry.uuid, &uuid_counts);
    }
}

/// Marks `partuuid_collides` and `uuid_collides` in one linear O(N) pass over a complete deduplicated listing.
pub fn resolve_collisions(entries: &mut [RailEntry]) {
    let identities: Vec<VolumeIdentity> = entries
        .iter()
        .filter(|entry| entry.group == Group::Device && entry.kind == Kind::Volume)
        .map(|entry| VolumeIdentity {
            device: entry.device.clone(),
            fstype: entry.fstype.clone(),
            uuid: entry.uuid.clone(),
            partuuid: entry.partuuid.clone(),
        })
        .collect();
    resolve_collisions_with_identities(entries, &identities);
}

impl RailEntry {
    /// Stable identifier for persisting a hidden volume row: unique partuuid, unique uuid, else device path.
    pub fn hide_key(&self) -> Option<String> {
        let partuuid = self.partuuid.trim();
        if !partuuid.is_empty()
            && !self.partuuid_collides
            && valid_hidden_text(partuuid, MAX_HIDDEN_ID_BYTES - 9)
        {
            return Some(format!("partuuid:{}", partuuid.to_ascii_lowercase()));
        }
        let uuid = self.uuid.trim();
        if !uuid.is_empty()
            && !self.uuid_collides
            && valid_hidden_text(uuid, MAX_HIDDEN_ID_BYTES - 5)
        {
            return Some(format!("uuid:{}", uuid.to_ascii_lowercase()));
        }
        let device = self.device.trim();
        if !device.is_empty() && valid_hidden_text(device, MAX_HIDDEN_ID_BYTES - 7) {
            return Some(format!("device:{device}"));
        }
        None
    }
}

pub use crate::uistate::{normalize_hidden_id, valid_hidden_id};

pub fn valid_hidden_text(text: &str, max_bytes: usize) -> bool {
    text.len() <= max_bytes && !text.chars().any(char::is_control)
}

pub fn sanitize_hidden_label(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.len() <= MAX_HIDDEN_LABEL_BYTES {
        return trimmed.to_owned();
    }
    let mut end = MAX_HIDDEN_LABEL_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].trim_end().to_owned()
}

/// Read validated, normalized, deduplicated hidden devices from `places.hiddenDevices`.
pub fn hidden_devices(state: &Json) -> Vec<HiddenDevice> {
    let Some(items) = state
        .get("places")
        .and_then(|places| places.get("hiddenDevices"))
        .and_then(Json::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if out.len() >= MAX_HIDDEN_DEVICES {
            break;
        }
        let Some(id) = item
            .get("id")
            .and_then(Json::as_str)
            .filter(|id| valid_hidden_id(id))
        else {
            continue;
        };
        let Some(label) = item
            .get("label")
            .and_then(Json::as_str)
            .filter(|label| valid_hidden_text(label, MAX_HIDDEN_LABEL_BYTES))
        else {
            continue;
        };
        let normalized = normalize_hidden_id(id);
        if out
            .iter()
            .any(|existing: &HiddenDevice| existing.id == normalized)
        {
            continue;
        }
        out.push(HiddenDevice {
            id: normalized,
            label: label.to_owned(),
        });
    }
    out
}

/// Whether `entry` is a device volume matched by any record in `hidden`, using borrowed comparisons only.
pub fn matches_hidden(entry: &RailEntry, hidden: &[HiddenDevice]) -> bool {
    if entry.group != Group::Device || entry.kind != Kind::Volume || hidden.is_empty() {
        return false;
    }
    let partuuid = entry.partuuid.trim();
    let partuuid_ok = !partuuid.is_empty() && !entry.partuuid_collides;
    let uuid = entry.uuid.trim();
    let uuid_ok = !uuid.is_empty() && !entry.uuid_collides;
    let device = entry.device.trim();
    let device_ok = !device.is_empty();
    hidden.iter().any(|item| {
        if let Some(raw) = item.id.strip_prefix("partuuid:") {
            partuuid_ok && !raw.trim().is_empty() && partuuid.eq_ignore_ascii_case(raw)
        } else if let Some(raw) = item.id.strip_prefix("uuid:") {
            uuid_ok && !raw.trim().is_empty() && uuid.eq_ignore_ascii_case(raw)
        } else if let Some(raw) = item.id.strip_prefix("device:") {
            device_ok && !raw.trim().is_empty() && device == raw
        } else {
            (partuuid_ok && partuuid.eq_ignore_ascii_case(&item.id))
                || (uuid_ok && uuid.eq_ignore_ascii_case(&item.id))
                || (device_ok && device == item.id)
        }
    })
}

pub fn to_json(entries: &[HiddenDevice]) -> Json {
    Json::Arr(
        entries
            .iter()
            .take(MAX_HIDDEN_DEVICES)
            .map(|entry| {
                Json::Obj(vec![
                    ("id".into(), Json::Str(entry.id.clone())),
                    ("label".into(), Json::Str(entry.label.clone())),
                ])
            })
            .collect(),
    )
}

/// Delta patch to add one hidden volume; applies concurrently under the ui.json lock.
pub fn hide_delta_patch(id: &str, label: &str) -> Option<Json> {
    if !valid_hidden_id(id) {
        return None;
    }
    Some(Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![(
            "hiddenDevices".into(),
            Json::Obj(vec![(
                normalize_hidden_id(id),
                Json::Str(sanitize_hidden_label(label)),
            )]),
        )]),
    )]))
}

/// Delta patch to hide one volume when not already stored and below the 64-item cap.
pub fn hide_patch(state: &Json, id: &str, label: &str) -> Option<Json> {
    if !valid_hidden_id(id) {
        return None;
    }
    let normalized = normalize_hidden_id(id);
    let list = hidden_devices(state);
    if list.iter().any(|entry| entry.id == normalized) || list.len() >= MAX_HIDDEN_DEVICES {
        return None;
    }
    hide_delta_patch(&normalized, label)
}

/// Delta patch to restore one hidden volume by id; applies concurrently under the ui.json lock.
pub fn show_patch(_state: &Json, id: &str) -> Json {
    let entries = if valid_hidden_id(id) {
        vec![(normalize_hidden_id(id), Json::Null)]
    } else {
        Vec::new()
    };
    Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![("hiddenDevices".into(), Json::Obj(entries))]),
    )])
}
