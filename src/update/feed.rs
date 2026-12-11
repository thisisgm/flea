use super::{channel, transport, version::Version, Channel};
use crate::jsondoc::{self, Json};

const RELEASES: &str = "https://github.com/thisisgm/flea/releases/download";
const ARCH: &str = std::env::consts::ARCH;
const MAX_FEED: u64 = 262_144;
const INVALID: &str = "the release feed is invalid";

#[derive(Debug)]
pub(super) struct Release {
    pub version: String,
    pub notes: String,
    pub min_state_version: u32,
    pub asset: Asset,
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

fn parse(
    data: &[u8],
    track: Channel,
    artifact: Artifact,
    package_checksum: impl FnOnce(&str, &str) -> Result<String, &'static str>,
) -> Result<Release, &'static str> {
    if data.len() as u64 > MAX_FEED {
        return Err(INVALID);
    }
    let input = std::str::from_utf8(data).map_err(|_| INVALID)?;
    let doc = jsondoc::parse(input).map_err(|_| INVALID)?;
    let version = field(&doc, "version")?;
    let parsed = Version::release(version).ok_or(INVALID)?;
    let tag = format!("v{version}");
    if integer(&doc, "schema_version")? != 1
        || channel::parse(field(&doc, "channel")?) != Some(track)
        || parsed.is_nightly() != (track == Channel::Nightly)
        || field(&doc, "tag_name")? != tag
        || !hex(field(&doc, "sha")?, &[7, 12, 40])
        || !timestamp(field(&doc, "published_at")?)
    {
        return Err(INVALID);
    }
    let min_state_version = integer(&doc, "min_state_version")?;
    let notes = doc.get("notes").and_then(Json::as_str).unwrap_or_default();
    if notes.len() > 64 * 1024
        || notes
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(INVALID);
    }
    let assets = doc.get("assets").ok_or(INVALID)?;
    let (name, sha256) = match artifact {
        Artifact::Tarball => {
            let name = format!("flea-{tag}-linux-{ARCH}.tar.gz");
            let asset = assets.get(&format!("linux-{ARCH}")).ok_or(INVALID)?;
            if field(asset, "name")? != name {
                return Err(INVALID);
            }
            (name, field(asset, "sha256")?.to_owned())
        }
        Artifact::Pacman if track == Channel::Nightly => {
            let pkgver = version.replace("-nightly.", "nightly.");
            let pkgrel = format!("{pkgver}-1");
            let name = format!("flea-nightly-{pkgrel}-{ARCH}.pkg.tar.zst");
            let assets = assets.as_object().ok_or(INVALID)?;
            let mut matches = assets.iter().filter_map(|(_, asset)| {
                (asset.get("name").and_then(Json::as_str) == Some(name.as_str())).then_some(asset)
            });
            let sha256 = match (matches.next(), matches.next()) {
                (Some(asset), None) => field(asset, "sha256")?.to_owned(),
                (None, None) => package_checksum(&tag, &name)?,
                _ => return Err(INVALID),
            };
            (name, sha256)
        }
        Artifact::Pacman => return Err(INVALID),
    };
    if !hex(&sha256, &[64]) {
        return Err(INVALID);
    }
    Ok(Release {
        version: version.to_owned(),
        notes: notes.to_owned(),
        min_state_version,
        asset: Asset {
            url: format!("{RELEASES}/{tag}/{name}"),
            name,
            sha256: sha256.to_ascii_lowercase(),
        },
    })
}

fn field<'a>(doc: &'a Json, key: &str) -> Result<&'a str, &'static str> {
    doc.get(key).and_then(Json::as_str).ok_or(INVALID)
}

fn integer(doc: &Json, key: &str) -> Result<u32, &'static str> {
    match doc.get(key) {
        Some(Json::Num(value)) => value.parse().map_err(|_| INVALID),
        _ => Err(INVALID),
    }
}

fn hex(value: &str, lengths: &[usize]) -> bool {
    lengths.contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

// Sample input: 2026-12-10T04:52:10Z.
fn timestamp(value: &str) -> bool {
    value.len() == 20
        && value
            .bytes()
            .zip(b"0000-00-00T00:00:00Z")
            .all(|(byte, expected)| {
                if *expected == b'0' {
                    byte.is_ascii_digit()
                } else {
                    byte == *expected
                }
            })
}

fn checksum(text: &[u8], name: &str) -> Option<String> {
    let mut matches = std::str::from_utf8(text).ok()?.lines().filter_map(|line| {
        let (digest, entry) = line.split_once("  ").or_else(|| line.split_once(" *"))?;
        (entry == name).then_some(digest)
    });
    let digest = matches.next()?;
    (matches.next().is_none() && hex(digest, &[64])).then(|| digest.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "0.4.4-nightly.20261210.142";
    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn fixture() -> String {
        format!(
            r#"{{"schema_version":1,"channel":"nightly","version":"{VERSION}",
        "tag_name":"v{VERSION}","sha":"6aacebfcb123", "published_at":"2026-12-10T04:52:10Z",
        "min_state_version":5,"assets":{{"linux-{ARCH}":{{"name":"flea-v{VERSION}-linux-{ARCH}.tar.gz",
        "sha256":"{HASH}"}}}}}}"#
        )
    }

    fn tarball(input: &[u8]) -> Result<Release, &'static str> {
        parse(
            input,
            Channel::Nightly,
            Artifact::Tarball,
            |_, _| unreachable!(),
        )
    }

    #[test]
    fn update_feed_pins_asset_name_and_url_to_the_validated_tag() {
        let release = tarball(fixture().as_bytes()).unwrap();
        assert_eq!(release.version, VERSION);
        assert_eq!(release.min_state_version, 5);
        assert_eq!(release.asset.sha256, HASH);
        assert_eq!(
            release.asset.url,
            format!("{RELEASES}/v{VERSION}/flea-v{VERSION}-linux-{ARCH}.tar.gz")
        );
        let stable = fixture()
            .replace(VERSION, "0.4.3")
            .replace("\"nightly\"", "\"stable\"");
        assert!(parse(
            stable.as_bytes(),
            Channel::Stable,
            Artifact::Tarball,
            |_, _| { unreachable!() }
        )
        .is_ok());
    }

    #[test]
    fn update_feed_rejects_invalid_versions_assets_and_oversize_documents() {
        let valid = fixture();
        for bad in [
            valid.replace(VERSION, "../escape"),
            valid.replace(VERSION, "0.4.4-nightly.20261210.abc"),
            valid.replace("\"nightly\"", "\"stable\""),
            valid.replace("flea-v", "https://evil.invalid/flea-v"),
            valid.replace("\"schema_version\":1", "\"schema_version\":2"),
            valid.replace(HASH, "bad"),
            format!("{valid}{}", " ".repeat(MAX_FEED as usize)),
        ] {
            assert!(tarball(bad.as_bytes()).is_err(), "{:.120}", bad);
        }
    }

    #[test]
    fn update_feed_pacman_can_use_exact_release_checksums() {
        let package = format!("flea-nightly-0.4.4nightly.20261210.142-1-{ARCH}.pkg.tar.zst");
        let input = fixture();
        let release = parse(
            input.as_bytes(),
            Channel::Nightly,
            Artifact::Pacman,
            |tag, name| {
                assert_eq!(tag, format!("v{VERSION}"));
                assert_eq!(name, package);
                let document = format!("{HASH}  {name}.sig\n{HASH}  {name}\n");
                Ok(checksum(document.as_bytes(), name).unwrap())
            },
        )
        .unwrap();
        assert_eq!(release.asset.name, package);
        let declared = input.replace(&format!("flea-v{VERSION}-linux-{ARCH}.tar.gz"), &package);
        assert!(parse(
            declared.as_bytes(),
            Channel::Nightly,
            Artifact::Pacman,
            |_, _| { unreachable!() }
        )
        .is_ok());
        let duplicate = format!("{HASH}  {package}\n{HASH}  {package}\n");
        assert_eq!(checksum(duplicate.as_bytes(), &package), None);
    }
}
