//! Release metadata shared by the launcher and the GUI.

use std::fmt;

const RELEASE_VERSION: Option<&str> = option_env!("FLEA_RELEASE_VERSION");
const RELEASE_CHANNEL: Option<&str> = option_env!("FLEA_RELEASE_CHANNEL");
const RELEASE_SHA: Option<&str> = option_env!("FLEA_RELEASE_SHA");

const _: () = {
    if let Some(version) = RELEASE_VERSION {
        assert!(
            is_valid_version(version),
            "invalid FLEA_RELEASE_VERSION: expected X.Y.Z or X.Y.Z-nightly.YYYYMMDD.RUN (decimal run or 7-digit hex SHA)"
        );
    }
    if let Some(channel) = RELEASE_CHANNEL {
        assert!(
            parse_channel(channel).is_some(),
            "invalid FLEA_RELEASE_CHANNEL: expected stable or nightly"
        );
    }
    if let Some(sha) = RELEASE_SHA {
        assert!(
            is_valid_sha(sha),
            "invalid FLEA_RELEASE_SHA: expected 7 or 12 hexadecimal digits"
        );
    }
};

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
}

impl fmt::Display for ReleaseChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn version() -> &'static str {
    RELEASE_VERSION.unwrap_or(env!("CARGO_PKG_VERSION"))
}

pub fn channel() -> ReleaseChannel {
    RELEASE_CHANNEL
        .and_then(parse_channel)
        .unwrap_or(ReleaseChannel::Stable)
}

pub fn build_sha() -> Option<&'static str> {
    RELEASE_SHA
}

// Sample input: "0.4.4-nightly.20261210.142"
const fn is_valid_version(text: &str) -> bool {
    let Some(minor) = after_version_dot(text.as_bytes()) else {
        return false;
    };
    let Some(patch) = after_version_dot(minor) else {
        return false;
    };
    let patch_len = digit_prefix_len(patch);
    if patch_len == 0 {
        return false;
    }
    let (_, suffix) = patch.split_at(patch_len);
    if suffix.is_empty() {
        return true;
    }

    let Some((b"-nightly.", stamp)) = suffix.split_at_checked(b"-nightly.".len()) else {
        return false;
    };
    let Some((date, [b'.', run @ ..])) = stamp.split_at_checked(8) else {
        return false;
    };
    digit_prefix_len(date) == date.len()
        && ((!run.is_empty() && digit_prefix_len(run) == run.len())
            || (run.len() == 7 && is_hex(run)))
}

// Sample input: b"4.4" yields Some(b"4").
const fn after_version_dot(bytes: &[u8]) -> Option<&[u8]> {
    let digits = digit_prefix_len(bytes);
    match bytes.split_at(digits) {
        (_, [b'.', rest @ ..]) if digits != 0 => Some(rest),
        _ => None,
    }
}

// Sample input: b"20261210.142" has 8 leading digits.
const fn digit_prefix_len(bytes: &[u8]) -> usize {
    let mut count = 0;
    while count < bytes.len() && bytes[count].is_ascii_digit() {
        count += 1;
    }
    count
}

// Sample input: "nightly"
const fn parse_channel(text: &str) -> Option<ReleaseChannel> {
    match text.as_bytes() {
        b"stable" => Some(ReleaseChannel::Stable),
        b"nightly" => Some(ReleaseChannel::Nightly),
        _ => None,
    }
}

// Sample input: "6aacebfcb123"
const fn is_valid_sha(text: &str) -> bool {
    matches!(text.len(), 7 | 12) && is_hex(text.as_bytes())
}

// Sample input: b"abcdef0"
const fn is_hex(mut bytes: &[u8]) -> bool {
    while let Some((byte, rest)) = bytes.split_first() {
        if !byte.is_ascii_hexdigit() {
            return false;
        }
        bytes = rest;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_metadata_uses_stamps_or_defaults() {
        assert_eq!(
            version(),
            RELEASE_VERSION.unwrap_or(env!("CARGO_PKG_VERSION"))
        );
        match RELEASE_CHANNEL {
            Some(stamp) => assert_eq!(channel().as_str(), stamp),
            None => assert_eq!(channel(), ReleaseChannel::Stable),
        }
        assert_eq!(build_sha(), RELEASE_SHA);
    }

    #[test]
    fn validates_stable_and_nightly_versions() {
        for text in [
            "1.2.3",
            "1.2.3-nightly.20261210.142",
            "1.2.3-nightly.20261210.abcdef0",
        ] {
            assert!(is_valid_version(text), "{text:?}");
        }
        for text in [
            "",
            " 1.2.3 ",
            "1.2",
            "1.2.3.4",
            "1..3",
            "1.2.3/../../4",
            "1.2.3\n",
            "1.2.\u{ff13}",
            "1.2.3-nightly.2026121.42",
            "1.2.3-nightly.20261210.",
            "1.2.3-nightly.20261210.abcdef",
            "1.2.3-nightly.20261210.abcdefg",
            "1.2.3-nightly.20261210.42.1",
        ] {
            assert!(!is_valid_version(text), "{text:?}");
        }
    }

    #[test]
    fn parses_release_channels_exactly() {
        assert_eq!(parse_channel("stable"), Some(ReleaseChannel::Stable));
        assert_eq!(parse_channel("nightly"), Some(ReleaseChannel::Nightly));
        for text in ["", "other", " nightly ", "n\u{ed}ghtly"] {
            assert_eq!(parse_channel(text), None);
        }
    }

    #[test]
    fn validates_short_commit_shas() {
        for sha in ["abcdef0", "6aacebfcb123", "ABCDEF0"] {
            assert!(is_valid_sha(sha), "{sha:?}");
        }
        for sha in [
            "",
            "abcdef",
            "12345678",
            "6aacebfcb12z",
            " abcdef0 ",
            "abcde\u{e9}",
        ] {
            assert!(!is_valid_sha(sha), "{sha:?}");
        }
    }
}
