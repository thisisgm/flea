//! Semantic file and folder status emblems, plugin wire validation, xattr parsing, and display settings.
use crate::jsondoc::Json;
use std::collections::{HashMap, HashSet};

/// Maximum viewport paths carried in one batched `emblems` request.
pub const MAX_PATHS: usize = 256;
/// Maximum path entries accepted in one `emblems` response object.
pub const MAX_RESPONSE_ENTRIES: usize = 512;
/// Maximum byte length of a single path key in requests, responses, or invalidations.
pub const MAX_PATH_BYTES: usize = 4096;
/// Maximum emblem slots shown per item.
pub const MAX_PER_PATH: usize = 2;
/// Maximum raw emblem strings accepted in one path array before ignoring extras.
const MAX_RAW_LIST: usize = 16;
/// Maximum byte length of one emblem token string on the wire.
const MAX_TOKEN_BYTES: usize = 64;
/// Tighter request deadline for viewport emblem queries so a stalled plugin never lingers.
pub const TIMEOUT_SECONDS: u64 = 3;

/// Fixed semantic emblem vocabulary shared by `user.sync.status` xattrs and `emblems` plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Emblem {
    Synced,
    Syncing,
    Partial,
    Conflict,
    Excluded,
    Shared,
    Error,
    Locked,
}

/// Up to two deduplicated semantic emblems attached to one row.
pub type EmblemPair = [Option<Emblem>; MAX_PER_PATH];

impl Emblem {
    pub const ALL: [Self; 8] = [
        Self::Synced,
        Self::Syncing,
        Self::Partial,
        Self::Conflict,
        Self::Excluded,
        Self::Shared,
        Self::Error,
        Self::Locked,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Self::Synced => "synced",
            Self::Syncing => "syncing",
            Self::Partial => "partial",
            Self::Conflict => "conflict",
            Self::Excluded => "excluded",
            Self::Shared => "shared",
            Self::Error => "error",
            Self::Locked => "locked",
        }
    }

    /// Strict lowercase token match for plugin wire responses.
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "synced" => Some(Self::Synced),
            "syncing" => Some(Self::Syncing),
            "partial" => Some(Self::Partial),
            "conflict" => Some(Self::Conflict),
            "excluded" => Some(Self::Excluded),
            "shared" => Some(Self::Shared),
            "error" => Some(Self::Error),
            "locked" => Some(Self::Locked),
            _ => None,
        }
    }

    /// Case-insensitive, whitespace-trimmed token match for `user.sync.status` xattr values.
    pub fn from_xattr_word(word: &str) -> Option<Self> {
        let trimmed = word.trim();
        Self::ALL
            .into_iter()
            .find(|emblem| emblem.word().eq_ignore_ascii_case(trimmed))
    }
}

/// Push one emblem into a fixed two-slot pair, ignoring duplicates and entries past the cap.
pub fn push_pair(pair: &mut EmblemPair, emblem: Emblem) {
    if pair[0] == Some(emblem) || pair[1] == Some(emblem) {
        return;
    }
    if pair[0].is_none() {
        pair[0] = Some(emblem);
    } else if pair[1].is_none() {
        pair[1] = Some(emblem);
    }
}

/// Count how many emblems are populated in a pair.
pub fn pair_len(pair: EmblemPair) -> usize {
    usize::from(pair[0].is_some()) + usize::from(pair[1].is_some())
}

/// Limit a pair to at most `max_count` (clamped to 1..=2) emblems.
pub fn clamp_pair(pair: EmblemPair, max_count: usize) -> EmblemPair {
    if max_count <= 1 {
        [pair[0], None]
    } else {
        pair
    }
}

/// Parse a `user.sync.status` xattr value (single word or comma-separated words) into up to two emblems.
pub fn parse_xattr(raw: &[u8]) -> EmblemPair {
    let mut pair = [None; MAX_PER_PATH];
    for part in raw.split(|&b| b == b',') {
        let Ok(text) = std::str::from_utf8(part) else {
            continue;
        };
        if let Some(emblem) = Emblem::from_xattr_word(text) {
            push_pair(&mut pair, emblem);
            if pair[1].is_some() {
                break;
            }
        }
    }
    pair
}

/// Corner of the icon or thumbnail where emblems anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EmblemCorner {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

impl EmblemCorner {
    pub const WORDS: [&str; 4] = ["bottom-right", "bottom-left", "top-right", "top-left"];

    pub const fn word(self) -> &'static str {
        match self {
            Self::BottomRight => "bottom-right",
            Self::BottomLeft => "bottom-left",
            Self::TopRight => "top-right",
            Self::TopLeft => "top-left",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "bottom-right" => Some(Self::BottomRight),
            "bottom-left" => Some(Self::BottomLeft),
            "top-right" => Some(Self::TopRight),
            "top-left" => Some(Self::TopLeft),
            _ => None,
        }
    }

    pub fn stored(data: &Json) -> Self {
        data.get("emblemCorner")
            .and_then(Json::as_str)
            .and_then(Self::from_word)
            .unwrap_or_default()
    }
}

/// Stored max emblem count per item (1 or 2, defaulting to 2).
pub fn stored_max_count(data: &Json) -> usize {
    match data.get("emblemMaxCount").and_then(Json::as_f64) {
        Some(1.0) => 1,
        _ => MAX_PER_PATH,
    }
}

/// Validate a plugin path string in `emblems` requests, responses, or invalidations.
pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && path.starts_with('/')
        && !path.contains('\0')
}

/// Validate an outbound `{"op":"emblems","paths":[...]}` request.
pub fn validate_request(value: &Json) -> Result<(), String> {
    let paths = value
        .get("paths")
        .and_then(Json::as_array)
        .filter(|items| !items.is_empty() && items.len() <= MAX_PATHS)
        .ok_or("invalid plugin emblems paths")?;
    for item in paths {
        let Some(path) = item.as_str() else {
            return Err("invalid plugin emblems path".into());
        };
        if !valid_path(path) {
            return Err("invalid plugin emblems path".into());
        }
    }
    Ok(())
}

/// Validate the wire shape of `{"op":"emblems","emblems":{...}}`.
/// Unknown emblem names, entries past 2, and non-viewport paths are tolerated and filtered by the host.
pub fn validate_response(value: &Json) -> Result<(), String> {
    let entries = value
        .get("emblems")
        .and_then(Json::as_object)
        .filter(|pairs| pairs.len() <= MAX_RESPONSE_ENTRIES)
        .ok_or("invalid plugin emblems")?;
    for (path, emblems) in entries {
        if !valid_path(path) {
            return Err("invalid plugin emblem path".into());
        }
        let list = emblems
            .as_array()
            .filter(|items| items.len() <= MAX_RAW_LIST)
            .ok_or("invalid plugin emblem list")?;
        for item in list {
            let Some(word) = item.as_str() else {
                return Err("invalid plugin emblem name".into());
            };
            if word.len() > MAX_TOKEN_BYTES || word.contains('\0') {
                return Err("invalid plugin emblem name".into());
            }
        }
    }
    Ok(())
}

/// Validate an unsolicited plugin invalidation notification: `{"op":"invalidate"}` or
/// `{"op":"invalidate","paths":["/abs/path", ...]}`.
pub fn validate_invalidation(value: &Json) -> Result<Option<Vec<String>>, String> {
    if value.get("op").and_then(Json::as_str) != Some("invalidate") {
        return Err("unexpected plugin notification".into());
    }
    let Some(raw) = value.get("paths") else {
        return Ok(None);
    };
    let items = raw
        .as_array()
        .filter(|items| items.len() <= MAX_PATHS)
        .ok_or("invalid plugin invalidation paths")?;
    let mut paths = Vec::with_capacity(items.len());
    for item in items {
        let Some(path) = item.as_str() else {
            return Err("invalid plugin invalidation path".into());
        };
        if !valid_path(path) {
            return Err("invalid plugin invalidation path".into());
        }
        paths.push(path.to_owned());
    }
    Ok(Some(paths))
}

/// Sanitize a validated `emblems` response against the requested viewport paths:
/// ignores non-viewport paths, ignores unknown emblem names, deduplicates, and caps to 2.
/// An explicit empty array `[]` for a viewport path is retained as `Some([None, None])` so
/// the plugin overrides any `user.sync.status` xattr on that path.
pub fn sanitize_response(
    value: &Json,
    viewport_paths: &HashSet<String, impl std::hash::BuildHasher>,
) -> HashMap<String, EmblemPair> {
    let mut out = HashMap::new();
    let Some(entries) = value.get("emblems").and_then(Json::as_object) else {
        return out;
    };
    for (path, raw_list) in entries {
        if !viewport_paths.contains(path.as_str()) {
            continue;
        }
        let Some(items) = raw_list.as_array() else {
            continue;
        };
        let mut pair = [None; MAX_PER_PATH];
        for item in items {
            if let Some(word) = item.as_str()
                && let Some(emblem) = Emblem::from_word(word)
            {
                push_pair(&mut pair, emblem);
                if pair[1].is_some() {
                    break;
                }
            }
        }
        out.insert(path.clone(), pair);
    }
    out
}

/// Resolve effective emblems for one path: earlier plugin entry wins over later plugins and xattr;
/// omitted paths fall back to `user.sync.status` xattr; result is clamped to `max_count`.
pub fn resolve<'a, S: std::hash::BuildHasher + 'a>(
    path: &str,
    plugins: impl IntoIterator<Item = &'a HashMap<String, EmblemPair, S>>,
    xattr: EmblemPair,
    max_count: usize,
) -> EmblemPair {
    for map in plugins {
        if let Some(&pair) = map.get(path) {
            return clamp_pair(pair, max_count);
        }
    }
    clamp_pair(xattr, max_count)
}

#[cfg(test)]
#[path = "emblems_tests.rs"]
mod tests;
