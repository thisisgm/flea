//! MIME-to-icon mappings contributed by enabled `file-icons` plugins.
use crate::jsondoc::Json;
use crate::mime_aliases::Aliases;
use std::collections::HashMap;

pub const MAX_ENTRIES: usize = 1024;
pub const MAX_MIME_BYTES: usize = 128;
pub const MAX_ICON_BYTES: usize = 1024;

// Sample input: "image/svg+xml" or "video/*".
pub fn valid_mime_key(key: &str) -> bool {
    if key.is_empty() || key.len() > MAX_MIME_BYTES || !key.is_ascii() {
        return false;
    }
    let Some((major, minor)) = key.split_once('/') else {
        return false;
    };
    if major.is_empty() || minor.is_empty() || minor.contains('/') {
        return false;
    }
    let token = |s: &str| {
        s.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#' | b'$' | b'&' | b'^' | b'_' | b'.' | b'+' | b'-'
                )
        })
    };
    token(major) && (minor == "*" || token(minor))
}

// Sample input: "org.inkscape.Inkscape" or "/usr/share/icons/hicolor/scalable/apps/vlc.svg".
pub fn valid_icon_value(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && value == trimmed
        && value.len() <= MAX_ICON_BYTES
        && !value.contains('\0')
        && !value.chars().any(char::is_control)
}

/// Validates a plugin's `{"op":"file-icons","icons":{...}}` response object.
pub fn validate_response(value: &Json) -> Result<(), String> {
    let entries = value
        .get("icons")
        .and_then(Json::as_object)
        .filter(|entries| entries.len() <= MAX_ENTRIES)
        .ok_or("invalid plugin file-icons")?;
    for (mime, icon) in entries {
        if !valid_mime_key(mime) {
            return Err("invalid plugin file-icons mime key".into());
        }
        let icon = icon
            .as_str()
            .filter(|s| valid_icon_value(s))
            .ok_or("invalid plugin file-icons value")?;
        let _ = icon;
    }
    Ok(())
}

/// Merged MIME-to-icon mapping cached across enabled healthy `file-icons` plugins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileIcons {
    exact_order: Vec<(String, String)>,
    exact: HashMap<String, String>,
    wildcard_order: Vec<(String, String)>,
    wildcard: HashMap<String, String>,
}

/// Pre-indexed alias-aware view of `FileIcons` for O(1) bidirectional MIME resolution.
#[derive(Clone, Debug, Default)]
pub struct ResolvedFileIcons {
    exact: HashMap<String, String>,
    canonical_exact: HashMap<String, String>,
    wildcard: HashMap<String, String>,
    canonical_wildcard: HashMap<String, String>,
}

impl FileIcons {
    pub fn is_empty(&self) -> bool {
        self.exact.is_empty() && self.wildcard.is_empty()
    }

    pub fn len(&self) -> usize {
        self.exact.len() + self.wildcard.len()
    }

    /// Merges validated answers in plugin listing order; earlier plugins win on duplicate keys.
    pub fn from_answers<'a>(answers: impl IntoIterator<Item = &'a Json>) -> Self {
        let mut merged = Self::default();
        for answer in answers {
            if answer.get("op").and_then(Json::as_str) != Some("file-icons") {
                continue;
            }
            let Some(entries) = answer
                .get("icons")
                .and_then(Json::as_object)
                .filter(|entries| entries.len() <= MAX_ENTRIES)
            else {
                continue;
            };
            for (mime, icon) in entries {
                if !valid_mime_key(mime) {
                    continue;
                }
                let Some(icon) = icon.as_str().filter(|s| valid_icon_value(s)) else {
                    continue;
                };
                let lower = mime.to_ascii_lowercase();
                if let Some(major) = lower.strip_suffix("/*") {
                    if !merged.wildcard.contains_key(major) {
                        merged
                            .wildcard_order
                            .push((major.to_owned(), icon.to_owned()));
                        merged.wildcard.insert(major.to_owned(), icon.to_owned());
                    }
                } else if !merged.exact.contains_key(&lower) {
                    merged.exact_order.push((lower.clone(), icon.to_owned()));
                    merged.exact.insert(lower, icon.to_owned());
                }
            }
        }
        merged
    }

    /// Exact MIME match wins over `type/*` wildcard match.
    pub fn resolve(&self, mime: &str) -> Option<&str> {
        if self.is_empty() {
            return None;
        }
        let lower = mime.to_ascii_lowercase();
        if let Some(icon) = self.exact.get(&lower) {
            return Some(icon.as_str());
        }
        let (major, _) = lower.split_once('/')?;
        self.wildcard.get(major).map(String::as_str)
    }

    /// Builds an O(1) bidirectional alias index preserving raw-exact and plugin-list priority.
    pub fn indexed(&self, aliases: &Aliases) -> ResolvedFileIcons {
        let mut canonical_exact = HashMap::with_capacity(self.exact_order.len());
        for (mime, icon) in &self.exact_order {
            let canonical = aliases.canonical(mime).to_ascii_lowercase();
            canonical_exact
                .entry(canonical)
                .or_insert_with(|| icon.clone());
        }
        let mut canonical_wildcard = HashMap::with_capacity(self.wildcard_order.len());
        for (major, icon) in &self.wildcard_order {
            canonical_wildcard
                .entry(major.clone())
                .or_insert_with(|| icon.clone());
        }
        ResolvedFileIcons {
            exact: self.exact.clone(),
            canonical_exact,
            wildcard: self.wildcard.clone(),
            canonical_wildcard,
        }
    }
}

impl ResolvedFileIcons {
    pub fn is_empty(&self) -> bool {
        self.exact.is_empty() && self.wildcard.is_empty()
    }

    /// Resolves raw exact, then canonical alias match (both sides canonicalized), then wildcards.
    pub fn resolve(&self, mime: &str, aliases: &Aliases) -> Option<&str> {
        if self.is_empty() {
            return None;
        }
        let raw = mime.to_ascii_lowercase();
        if let Some(icon) = self.exact.get(&raw) {
            return Some(icon.as_str());
        }
        let canonical = aliases.canonical(&raw).to_ascii_lowercase();
        if let Some(icon) = self.canonical_exact.get(&canonical) {
            return Some(icon.as_str());
        }
        if let Some((major, _)) = raw.split_once('/') {
            if let Some(icon) = self.wildcard.get(major) {
                return Some(icon.as_str());
            }
        }
        if canonical != raw {
            if let Some((major, _)) = canonical.split_once('/') {
                if let Some(icon) = self.canonical_wildcard.get(major) {
                    return Some(icon.as_str());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsondoc;

    #[test]
    fn mime_key_and_icon_validation_rejects_malformed_entries() {
        for good in [
            "image/svg+xml",
            "application/vnd.oasis.opendocument.text",
            "video/*",
            "TEXT/PLAIN",
        ] {
            assert!(valid_mime_key(good), "{good}");
        }
        for bad in [
            "",
            "image",
            "image/",
            "/png",
            "image/a/b",
            "*/*",
            "image/a b",
            "image/png\n",
        ] {
            assert!(!valid_mime_key(bad), "{bad}");
        }
        assert!(valid_icon_value("org.inkscape.Inkscape"));
        assert!(valid_icon_value(
            "/usr/share/icons/hicolor/scalable/apps/vlc.svg"
        ));
        for bad in ["", "   ", " vlc", "vlc\n", "vlc\0"] {
            assert!(!valid_icon_value(bad), "{bad}");
        }
    }

    #[test]
    fn validation_enforces_entry_mime_and_icon_byte_boundaries() {
        let max_mime = format!("a/{}", "b".repeat(MAX_MIME_BYTES - 2));
        let over_mime = format!("a/{}", "b".repeat(MAX_MIME_BYTES - 1));
        assert_eq!(max_mime.len(), MAX_MIME_BYTES);
        assert!(valid_mime_key(&max_mime));
        assert!(!valid_mime_key(&over_mime));

        let max_icon = "x".repeat(MAX_ICON_BYTES);
        let over_icon = "x".repeat(MAX_ICON_BYTES + 1);
        assert!(valid_icon_value(&max_icon));
        assert!(!valid_icon_value(&over_icon));

        let make_answer = |count: usize| {
            let pairs = (0..count)
                .map(|index| (format!("application/x-t{index}"), Json::Str("icon".into())))
                .collect();
            Json::Obj(vec![
                ("op".into(), Json::Str("file-icons".into())),
                ("icons".into(), Json::Obj(pairs)),
            ])
        };
        let at_cap = make_answer(MAX_ENTRIES);
        let over_cap = make_answer(MAX_ENTRIES + 1);
        assert!(validate_response(&at_cap).is_ok());
        assert!(validate_response(&over_cap).is_err());
        assert_eq!(FileIcons::from_answers([&at_cap]).len(), MAX_ENTRIES);
        assert!(FileIcons::from_answers([&over_cap]).is_empty());
    }

    #[test]
    fn resolve_prefers_exact_over_wildcard_and_respects_plugin_order() {
        let first = jsondoc::parse(
            r#"{"op":"file-icons","icons":{"image/svg+xml":"org.inkscape.Inkscape","video/*":"vlc"}}"#,
        )
        .unwrap();
        let second = jsondoc::parse(
            r#"{"op":"file-icons","icons":{"image/svg+xml":"other-svg","video/mp4":"mpv","application/pdf":"evince"}}"#,
        )
        .unwrap();
        let map = FileIcons::from_answers([&first, &second]);
        assert_eq!(map.resolve("IMAGE/SVG+XML"), Some("org.inkscape.Inkscape"));
        assert_eq!(map.resolve("video/mp4"), Some("mpv"));
        assert_eq!(map.resolve("video/webm"), Some("vlc"));
        assert_eq!(map.resolve("application/pdf"), Some("evince"));
        assert_eq!(map.resolve("text/plain"), None);
    }

    #[test]
    fn resolved_matches_shared_mime_aliases_in_both_directions() {
        // Real shared-mime-info direction: alias first, canonical second.
        let aliases =
            Aliases::from_sources(["video/x-matroska video/matroska\nimage/heic image/heif\n"]);
        let alias_keyed = jsondoc::parse(
            r#"{"op":"file-icons","icons":{"video/*":"vlc","video/x-matroska":"mkv-tool","image/heif":"heif-tool"}}"#,
        )
        .unwrap();
        let resolved = FileIcons::from_answers([&alias_keyed]).indexed(&aliases);
        assert_eq!(
            resolved.resolve("video/matroska", &aliases),
            Some("mkv-tool")
        );
        assert_eq!(
            resolved.resolve("video/x-matroska", &aliases),
            Some("mkv-tool")
        );
        assert_eq!(resolved.resolve("image/heic", &aliases), Some("heif-tool"));
        assert_eq!(resolved.resolve("video/webm", &aliases), Some("vlc"));

        // Raw exact match beats a canonicalized alias key from an earlier entry.
        let both_keys = jsondoc::parse(
            r#"{"op":"file-icons","icons":{"video/x-matroska":"alias-icon","video/matroska":"canonical-icon"}}"#,
        )
        .unwrap();
        let both_resolved = FileIcons::from_answers([&both_keys]).indexed(&aliases);
        assert_eq!(
            both_resolved.resolve("video/matroska", &aliases),
            Some("canonical-icon")
        );
        assert_eq!(
            both_resolved.resolve("video/x-matroska", &aliases),
            Some("alias-icon")
        );
    }
}
