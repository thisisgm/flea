//! MIME-to-icon mappings contributed by enabled `file-icons` plugins.
use crate::jsondoc::Json;
use std::collections::HashMap;

pub const MAX_ENTRIES: usize = 1024;
pub const MAX_MIME_BYTES: usize = 128;
pub const MAX_ICON_BYTES: usize = 1024;

/// Canonical MIME alias lookup table loaded off the UI thread.
#[derive(Clone, Debug, Default)]
pub struct MimeAliases {
    to_canonical: HashMap<String, String>,
}

impl MimeAliases {
    pub fn load() -> Self {
        let mut to_canonical = HashMap::new();
        for text in crate::mime_dirs::read_mime_files_low_to_high("aliases") {
            Self::merge_text(&mut to_canonical, &text);
        }
        Self { to_canonical }
    }

    pub fn parse(text: &str) -> Self {
        let mut to_canonical = HashMap::new();
        Self::merge_text(&mut to_canonical, text);
        Self { to_canonical }
    }

    // Sample input, /usr/share/mime/aliases: "image/heic image/heif".
    fn merge_text(out: &mut HashMap<String, String>, text: &str) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((alias, canonical)) = line.split_once(' ') {
                let alias = alias.trim();
                let canonical = canonical.trim();
                if !alias.is_empty() && !canonical.is_empty() {
                    out.insert(alias.to_string(), canonical.to_string());
                }
            }
        }
    }

    pub fn canonical<'a>(&'a self, mime: &'a str) -> &'a str {
        self.to_canonical.get(mime).map_or(mime, String::as_str)
    }
}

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
    exact: HashMap<String, String>,
    wildcard: HashMap<String, String>,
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
                    merged
                        .wildcard
                        .entry(major.to_owned())
                        .or_insert_with(|| icon.to_owned());
                } else {
                    merged.exact.entry(lower).or_insert_with(|| icon.to_owned());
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

    /// Checks exact matches (raw then canonical alias) before `type/*` wildcards.
    pub fn resolve_with_canonical(&self, mime: &str, canonical: &str) -> Option<&str> {
        if self.is_empty() {
            return None;
        }
        let raw = mime.to_ascii_lowercase();
        if let Some(icon) = self.exact.get(&raw) {
            return Some(icon.as_str());
        }
        let canonical_lower = canonical.to_ascii_lowercase();
        if canonical_lower != raw {
            if let Some(icon) = self.exact.get(&canonical_lower) {
                return Some(icon.as_str());
            }
        }
        if let Some((major, _)) = raw.split_once('/') {
            if let Some(icon) = self.wildcard.get(major) {
                return Some(icon.as_str());
            }
        }
        if canonical_lower != raw {
            if let Some((major, _)) = canonical_lower.split_once('/') {
                if let Some(icon) = self.wildcard.get(major) {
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
    fn resolve_with_canonical_prefers_exact_alias_over_raw_wildcard() {
        let reply = jsondoc::parse(
            r#"{"op":"file-icons","icons":{"video/*":"vlc","video/x-matroska":"mkv-tool"}}"#,
        )
        .unwrap();
        let map = FileIcons::from_answers([&reply]);
        assert_eq!(
            map.resolve_with_canonical("video/matroska", "video/x-matroska"),
            Some("mkv-tool")
        );
        assert_eq!(
            map.resolve_with_canonical("video/webm", "video/webm"),
            Some("vlc")
        );
    }
}
