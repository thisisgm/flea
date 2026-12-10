//! Release metadata shared by the launcher and the GUI.

use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReleaseChannel {
    Stable,
    Nightly,
}

impl ReleaseChannel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    // Sample input: "nightly"
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "stable" => Some(Self::Stable),
            "nightly" => Some(Self::Nightly),
            _ => None,
        }
    }
}

impl fmt::Display for ReleaseChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn version() -> &'static str {
    version_from(option_env!("FLEA_RELEASE_VERSION"))
}

pub fn channel() -> ReleaseChannel {
    channel_from(option_env!("FLEA_RELEASE_CHANNEL"), version())
}

pub fn build_sha() -> Option<&'static str> {
    sha_from(option_env!("FLEA_RELEASE_SHA"))
}

pub fn build_date() -> Option<&'static str> {
    date_from(option_env!("FLEA_RELEASE_DATE"))
}

pub fn version_line() -> String {
    format_version_line(version())
}

// Sample input: Some(" 0.4.4-nightly.20261210.142 ")
fn version_from(text: Option<&str>) -> &str {
    text.map(str::trim)
        .filter(|text| valid_release_version(text))
        .unwrap_or(env!("CARGO_PKG_VERSION"))
}

// Sample input: "0.4.4-nightly.20261210.142"
fn valid_release_version(text: &str) -> bool {
    let (base, nightly) = match text.split_once("-nightly.") {
        Some((base, suffix)) => (base, Some(suffix)),
        None => (text, None),
    };
    let mut parts = base.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if !digits(major) || !digits(minor) || !digits(patch) {
        return false;
    }
    nightly.is_none_or(|suffix| {
        suffix
            .split_once('.')
            .is_some_and(|(date, run)| date.len() == 8 && digits(date) && digits(run))
    })
}

// Sample input: Some("nightly") and "0.4.4"
fn channel_from(text: Option<&str>, version: &str) -> ReleaseChannel {
    if text.and_then(ReleaseChannel::parse) == Some(ReleaseChannel::Nightly)
        || version.contains("-nightly.")
    {
        ReleaseChannel::Nightly
    } else {
        ReleaseChannel::Stable
    }
}

// Sample input: Some("6aacebfcb123")
fn sha_from(text: Option<&str>) -> Option<&str> {
    text.map(str::trim)
        .filter(|sha| sha.len() == 12 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
}

// Sample input: Some("2026-12-10")
fn date_from(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|date| {
        let mut parts = date.split('-');
        matches!(
            (parts.next(), parts.next(), parts.next(), parts.next()),
            (Some(year), Some(month), Some(day), None)
                if year.len() == 4 && month.len() == 2 && day.len() == 2
                    && digits(year) && digits(month) && digits(day)
        )
    })
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn format_version_line(version: &str) -> String {
    format!("flea {version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHTLY: &str = "0.4.4-nightly.20261210.142";

    #[test]
    fn default_metadata_uses_package_version_and_stable_channel() {
        let version = version_from(None);
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
        assert_eq!(channel_from(None, version), ReleaseChannel::Stable);
        assert_eq!(sha_from(None), None);
        assert_eq!(date_from(None), None);
    }

    #[test]
    fn explicit_stable_version_and_channel_are_trimmed() {
        let version = version_from(Some(" 1.2.3 "));
        assert_eq!(version, "1.2.3");
        assert_eq!(
            channel_from(Some(" stable "), version),
            ReleaseChannel::Stable
        );
        assert_eq!(ReleaseChannel::Stable.to_string(), "stable");
        assert_eq!(format_version_line(version), "flea 1.2.3");
    }

    #[test]
    fn nightly_version_carries_its_channel_even_without_a_channel_stamp() {
        let version = version_from(Some(NIGHTLY));
        assert_eq!(version, NIGHTLY);
        for channel in [
            None,
            Some(""),
            Some("stable"),
            Some("nightly"),
            Some("other"),
        ] {
            assert_eq!(channel_from(channel, version), ReleaseChannel::Nightly);
        }
        assert_eq!(
            channel_from(Some("nightly"), "1.2.3"),
            ReleaseChannel::Nightly
        );
        assert_eq!(ReleaseChannel::Nightly.to_string(), "nightly");
        assert_eq!(format_version_line(version), format!("flea {NIGHTLY}"));
        assert_eq!(sha_from(Some(" 6aacebfcb123 ")), Some("6aacebfcb123"));
        assert_eq!(date_from(Some(" 2026-12-10 ")), Some("2026-12-10"));
    }

    #[test]
    fn empty_and_invalid_stamps_use_safe_defaults() {
        for text in [
            "",
            "   ",
            "1.2",
            "1.2.3.4",
            "1..3",
            "1.2.3/../../4",
            "1.2.3 nightly",
            "1.2.3-nightly.2026121.42",
            "1.2.3-nightly.20261210.abcdef",
            "1.2.3-nightly.20261210.42.1",
        ] {
            assert_eq!(version_from(Some(text)), env!("CARGO_PKG_VERSION"));
        }
        for text in ["", "other"] {
            assert_eq!(ReleaseChannel::parse(text), None);
            assert_eq!(channel_from(Some(text), "1.2.3"), ReleaseChannel::Stable);
        }
        for text in ["", "6aacebf", "6aacebfcb12z"] {
            assert_eq!(sha_from(Some(text)), None);
        }
        for text in ["", "20261210", "2026-1-10", "2026-12-az"] {
            assert_eq!(date_from(Some(text)), None);
        }
    }
}
