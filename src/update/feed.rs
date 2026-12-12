use super::{
    channel, transport,
    version::{valid_date, Version},
    Channel,
};
use crate::jsondoc::{self, Json};

const RELEASES: &str = "https://github.com/thisisgm/flea/releases/download";
const ARCH: &str = std::env::consts::ARCH;
const MAX_FEED: u64 = 262_144;
const MAX_NOTES: usize = 64 * 1024;
const COMMIT_SHA_LENGTHS: &[usize] = &[7, 12, 40];
const SHA256_LENGTH: usize = 64;
const SCHEMA_VERSION: u32 = 1;
const LEGACY_PKGREL: u32 = 1;
const ASSET_NAME_ERROR: &str = "invalid release feed field: assets.name";
const ASSET_DIGEST_ERROR: &str = "invalid release feed field: assets.sha256";

#[derive(Debug)]
pub(super) struct Release {
    pub version: String,
    pub package_version: Option<PackageVersion>,
    pub notes: Option<String>,
    pub min_state_version: u32,
    pub asset: Asset,
}

#[derive(Debug)]
pub(super) struct PackageVersion {
    pub text: String,
    pub parsed: Version,
}

#[derive(Debug)]
pub(super) struct Asset {
    pub name: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Clone, Copy)]
pub(super) enum Artifact {
    Tarball,
    Pacman,
}

pub(super) fn latest(track: Channel, artifact: Artifact) -> Result<Release, &'static str> {
    let url = format!("{RELEASES}/update-feed/{track}.json");
    let data = transport::small(&url, MAX_FEED)?;
    parse(&data, track, artifact, |tag, name| {
        let sums = transport::small(&format!("{RELEASES}/{tag}/SHASUMS256.txt"), MAX_FEED)?;
        checksum(&sums, name).ok_or("the release checksums do not identify the package")
    })
}

// Sample input: {"schema_version":1,"channel":"stable","version":"0.4.4","tag_name":"v0.4.4","sha":"6aacebf","published_at":"2026-12-10T04:52:10Z","min_state_version":4,"assets":{"linux-x86_64":{"name":"flea-v0.4.4-linux-x86_64.tar.gz","sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}}}
fn parse(
    data: &[u8],
    track: Channel,
    artifact: Artifact,
    package_checksum: impl FnOnce(&str, &str) -> Result<String, &'static str>,
) -> Result<Release, &'static str> {
    if data.len() as u64 > MAX_FEED {
        return Err("the release feed exceeds its size limit");
    }
    let input = std::str::from_utf8(data).map_err(|_| "the release feed is not UTF-8")?;
    let doc = jsondoc::parse(input).map_err(|_| "the release feed is not valid JSON")?;
    if integer(&doc, "schema_version") != Some(SCHEMA_VERSION) {
        return Err("invalid release feed field: schema_version");
    }
    if field(&doc, "channel").and_then(channel::parse) != Some(track) {
        return Err("invalid release feed field: channel");
    }
    let version = field(&doc, "version")
        .filter(|version| {
            Version::release(version).is_some_and(|v| v.is_nightly() == (track == Channel::Nightly))
        })
        .ok_or("invalid release feed field: version")?;
    let tag = format!("v{version}");
    if field(&doc, "tag_name") != Some(tag.as_str()) {
        return Err("invalid release feed field: tag_name");
    }
    if !field(&doc, "sha").is_some_and(|sha| hex(sha, COMMIT_SHA_LENGTHS)) {
        return Err("invalid release feed field: sha");
    }
    if !field(&doc, "published_at").is_some_and(timestamp) {
        return Err("invalid release feed field: published_at");
    }
    let min_state_version = integer(&doc, "min_state_version")
        .ok_or("invalid release feed field: min_state_version")?;
    let notes = field(&doc, "notes");
    if notes.is_some_and(|text| {
        text.len() > MAX_NOTES
            || text
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t')
    }) {
        return Err("invalid release feed field: notes");
    }
    let assets = doc
        .get("assets")
        .filter(|assets| assets.as_object().is_some())
        .ok_or("invalid release feed field: assets")?;
    let (name, sha256, package_version) = match artifact {
        Artifact::Tarball => {
            let name = format!("flea-{tag}-linux-{ARCH}.tar.gz");
            let asset = assets
                .get(&format!("linux-{ARCH}"))
                .ok_or(ASSET_NAME_ERROR)?;
            if field(asset, "name") != Some(name.as_str()) {
                return Err(ASSET_NAME_ERROR);
            }
            (
                name,
                field(asset, "sha256").ok_or(ASSET_DIGEST_ERROR)?.to_owned(),
                None,
            )
        }
        Artifact::Pacman if track == Channel::Nightly => {
            let (name, sha256, version) = package_asset(assets, version, &tag, package_checksum)?;
            (name, sha256, Some(version))
        }
        Artifact::Pacman => return Err("the release feed does not offer a Stable pacman asset"),
    };
    if !hex(&sha256, &[SHA256_LENGTH]) {
        return Err(ASSET_DIGEST_ERROR);
    }
    Ok(Release {
        version: version.to_owned(),
        package_version,
        notes: notes.map(str::to_owned),
        min_state_version,
        asset: Asset {
            url: format!("{RELEASES}/{tag}/{name}"),
            name,
            sha256: sha256.to_ascii_lowercase(),
        },
    })
}

// Sample input: "flea-nightly-0.4.4nightly.20261210.142-2-x86_64.pkg.tar.zst"
fn package_asset(
    assets: &Json,
    version: &str,
    tag: &str,
    package_checksum: impl FnOnce(&str, &str) -> Result<String, &'static str>,
) -> Result<(String, String, PackageVersion), &'static str> {
    let pkgver = version.replace("-nightly.", "nightly.");
    let prefix = format!("flea-nightly-{pkgver}-");
    let suffix = format!("-{ARCH}.pkg.tar.zst");
    let mut matches = assets
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, asset)| {
            let name = field(asset, "name")?;
            let package = name.strip_prefix("flea-nightly-")?.strip_suffix(&suffix)?;
            let version = Version::package(package)?;
            name.starts_with(&prefix)
                .then_some((name, asset, package, version))
        });
    match (matches.next(), matches.next()) {
        (Some((name, asset, package, parsed)), None) => Ok((
            name.to_owned(),
            field(asset, "sha256").ok_or(ASSET_DIGEST_ERROR)?.to_owned(),
            PackageVersion {
                text: package.to_owned(),
                parsed,
            },
        )),
        (None, None) => {
            let text = format!("{pkgver}-{LEGACY_PKGREL}");
            let parsed = Version::package(&text).ok_or(ASSET_NAME_ERROR)?;
            let name = format!("flea-nightly-{text}{suffix}");
            let digest = package_checksum(tag, &name)?;
            Ok((name, digest, PackageVersion { text, parsed }))
        }
        _ => Err(ASSET_NAME_ERROR),
    }
}

fn field<'a>(doc: &'a Json, key: &str) -> Option<&'a str> {
    doc.get(key).and_then(Json::as_str)
}

// Sample input: ({"min_state_version":4}, "min_state_version").
fn integer(doc: &Json, key: &str) -> Option<u32> {
    match doc.get(key) {
        Some(Json::Num(value)) => value.parse().ok(),
        _ => None,
    }
}

fn hex(value: &str, lengths: &[usize]) -> bool {
    lengths.contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

// Sample input: 2026-12-10T04:52:10Z.
fn timestamp(value: &str) -> bool {
    const FORMAT: &[u8] = b"0000-00-00T00:00:00Z";
    if value.len() != FORMAT.len()
        || !value.bytes().zip(FORMAT).all(|(byte, expected)| {
            if *expected == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == *expected
            }
        })
    {
        return false;
    }
    let [Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)] =
        [0..4, 5..7, 8..10, 11..13, 14..16, 17..19]
            .map(|range| value.get(range)?.parse::<u32>().ok())
    else {
        return false;
    };
    valid_date(year, month, day) && hour < 24 && minute < 60 && second < 60
}

// Sample input: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  flea.pkg.tar.zst\n".
fn checksum(text: &[u8], name: &str) -> Option<String> {
    let mut matches = std::str::from_utf8(text).ok()?.lines().filter_map(|line| {
        let (digest, entry) = line.split_once("  ").or_else(|| line.split_once(" *"))?;
        (entry == name).then_some(digest)
    });
    let digest = matches.next()?;
    (matches.next().is_none() && hex(digest, &[SHA256_LENGTH])).then(|| digest.to_owned())
}

#[cfg(test)]
#[path = "feed_tests.rs"]
mod tests;
