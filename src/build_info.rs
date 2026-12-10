//! Release metadata shared by the launcher and the GUI.

use std::fmt;

const METADATA: Metadata<'static> = match resolve_metadata(
    env!("CARGO_PKG_VERSION"),
    option_env!("FLEA_RELEASE_VERSION"),
    option_env!("FLEA_RELEASE_CHANNEL"),
    option_env!("FLEA_RELEASE_SHA"),
) {
    Ok(metadata) => metadata,
    Err(StampError::VersionSyntax) => panic!(
        "invalid FLEA_RELEASE_VERSION: expected X.Y.Z or X.Y.Z-nightly.YYYYMMDD.RUN (decimal run or 7-digit hex SHA)"
    ),
    Err(StampError::VersionBase) => {
        panic!("invalid FLEA_RELEASE_VERSION: base must match CARGO_PKG_VERSION")
    }
    Err(StampError::ChannelSyntax) => panic!("invalid FLEA_RELEASE_CHANNEL: expected stable or nightly"),
    Err(StampError::ChannelMismatch) => panic!("FLEA_RELEASE_CHANNEL disagrees with FLEA_RELEASE_VERSION"),
    Err(StampError::ShaSyntax) => panic!("invalid FLEA_RELEASE_SHA: expected 7 or 12 lowercase hexadecimal digits"),
};

const _: () = {
    let _ = METADATA;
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

#[derive(Debug, Eq, PartialEq)]
struct Metadata<'a> {
    version: &'a str,
    channel: ReleaseChannel,
    sha: Option<&'a str>,
}

#[derive(Debug, Eq, PartialEq)]
enum StampError {
    VersionSyntax,
    VersionBase,
    ChannelSyntax,
    ChannelMismatch,
    ShaSyntax,
}

pub fn version() -> &'static str {
    METADATA.version
}

pub fn channel() -> ReleaseChannel {
    METADATA.channel
}

pub fn build_sha() -> Option<&'static str> {
    METADATA.sha
}

// Sample input: ("1.2.3", Some("1.2.3-nightly.20261210.142"), None, None) derives Nightly.
const fn resolve_metadata<'a>(
    pkg_version: &'a str,
    version_env: Option<&'a str>,
    channel_env: Option<&str>,
    sha_env: Option<&'a str>,
) -> Result<Metadata<'a>, StampError> {
    let (version, stamped_channel) = match version_env {
        Some(version) => {
            let Some((base, channel)) = parse_version(version) else {
                return Err(StampError::VersionSyntax);
            };
            if !same_bytes(base, pkg_version.as_bytes()) {
                return Err(StampError::VersionBase);
            }
            (version, Some(channel))
        }
        None => (pkg_version, Some(ReleaseChannel::Stable)),
    };
    let channel = match channel_env {
        Some(channel) => {
            let Some(channel) = parse_channel(channel) else {
                return Err(StampError::ChannelSyntax);
            };
            if matches!(
                (stamped_channel, channel),
                (Some(ReleaseChannel::Stable), ReleaseChannel::Nightly)
                    | (Some(ReleaseChannel::Nightly), ReleaseChannel::Stable)
            ) {
                return Err(StampError::ChannelMismatch);
            }
            channel
        }
        None => match stamped_channel {
            Some(channel) => channel,
            None => ReleaseChannel::Stable,
        },
    };
    if let Some(sha) = sha_env {
        if !is_valid_sha(sha) {
            return Err(StampError::ShaSyntax);
        }
    }
    Ok(Metadata {
        version,
        channel,
        sha: sha_env,
    })
}

// Sample input: "0.4.4-nightly.20261210.142" yields (b"0.4.4", Nightly).
const fn parse_version(text: &str) -> Option<(&[u8], ReleaseChannel)> {
    let Some(minor) = after_version_dot(text.as_bytes()) else {
        return None;
    };
    let Some(patch) = after_version_dot(minor) else {
        return None;
    };
    let patch_len = digit_prefix_len(patch);
    if patch_len == 0 {
        return None;
    }
    let (_, suffix) = patch.split_at(patch_len);
    if suffix.is_empty() {
        return Some((text.as_bytes(), ReleaseChannel::Stable));
    }

    let Some((b"-nightly.", stamp)) = suffix.split_at_checked(b"-nightly.".len()) else {
        return None;
    };
    let Some((date, [b'.', run @ ..])) = stamp.split_at_checked(8) else {
        return None;
    };
    if digit_prefix_len(date) != date.len()
        || !((!run.is_empty() && digit_prefix_len(run) == run.len())
            || (run.len() == 7 && is_hex(run)))
    {
        return None;
    }
    let (base, _) = text.as_bytes().split_at(text.len() - suffix.len());
    Some((base, ReleaseChannel::Nightly))
}

const fn same_bytes(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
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
    if !matches!(text.len(), 7 | 12) {
        return false;
    }
    let mut bytes = text.as_bytes();
    while let Some((byte, rest)) = bytes.split_first() {
        if !matches!(byte, b'0'..=b'9' | b'a'..=b'f') {
            return false;
        }
        bytes = rest;
    }
    true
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
#[path = "build_info_tests.rs"]
mod tests;
