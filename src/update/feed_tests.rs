use super::*;

const VERSION: &str = "0.4.4-nightly.20261210.142";
const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PACKAGE_HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SIGNATURE_HASH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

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

fn declared_package(version: &str, name: &str) -> Release {
    let mut input = fixture().replace(VERSION, version);
    input.truncate(input.trim_end_matches('}').len());
    input.push_str(&format!(
        r#"}},"pacman-{ARCH}":{{"name":"{name}","sha256":"{PACKAGE_HASH}"}}}}}}"#
    ));
    parse(
        input.as_bytes(),
        Channel::Nightly,
        Artifact::Pacman,
        |_, _| panic!("declared package should not require checksum fallback"),
    )
    .unwrap()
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
fn update_feed_names_invalid_tag_and_timestamp_fields() {
    let valid = fixture();
    let wrong_tag = valid.replace(
        &format!("\"tag_name\":\"v{VERSION}\""),
        r#""tag_name":"v0.4.3""#,
    );
    assert_eq!(
        tarball(wrong_tag.as_bytes()).unwrap_err(),
        "invalid release feed field: tag_name"
    );
    for invalid in [
        "2026-02-29T04:52:10Z",
        "2026-02-30T04:52:10Z",
        "2026-12-10T24:52:10Z",
        "2026-12-10T04:60:10Z",
        "2026-12-10T04:52:60Z",
    ] {
        let wrong_time = valid.replace("2026-12-10T04:52:10Z", invalid);
        assert_eq!(
            tarball(wrong_time.as_bytes()).unwrap_err(),
            "invalid release feed field: published_at"
        );
    }
    assert!(timestamp("2000-02-29T23:59:59Z"));
}

#[test]
fn update_feed_pacman_can_use_exact_release_checksums() {
    let package = format!("flea-nightly-0.4.4nightly.20261210.142-1-{ARCH}.pkg.tar.zst");
    let input = fixture();
    let mut fallback_calls = 0;
    let release = parse(
        input.as_bytes(),
        Channel::Nightly,
        Artifact::Pacman,
        |tag, name| {
            fallback_calls += 1;
            assert_eq!(tag, format!("v{VERSION}"));
            assert_eq!(name, package);
            let tarball = format!("flea-v{VERSION}-linux-{ARCH}.tar.gz");
            let document = format!(
                "{SIGNATURE_HASH}  {name}.sig\n{HASH}  {tarball}\n{PACKAGE_HASH}  {name}\n"
            );
            Ok(checksum(document.as_bytes(), name).unwrap())
        },
    )
    .unwrap();
    assert_eq!(release.asset.name, package);
    assert_eq!(release.asset.sha256, PACKAGE_HASH);
    let version = release.package_version.unwrap();
    assert_eq!(version.text, "0.4.4nightly.20261210.142-1");
    assert_eq!(Some(version.parsed), Version::package(&version.text));
    assert_eq!(fallback_calls, 1);
    for revision in [1, 2] {
        let name = format!("flea-nightly-0.4.4nightly.20261210.142-{revision}-{ARCH}.pkg.tar.zst");
        let release = declared_package(VERSION, &name);
        assert_eq!(release.asset.name, name);
        assert_eq!(release.asset.sha256, PACKAGE_HASH);
        assert_eq!(release.asset.url, format!("{RELEASES}/v{VERSION}/{name}"));
    }
    let duplicate = format!("{HASH}  {package}\n{HASH}  {package}\n");
    assert_eq!(checksum(duplicate.as_bytes(), &package), None);
}

#[test]
fn update_nightly_package_checks_order_releases_before_revisions() {
    use super::super::{from_release, Kind, State};

    for ((installed_run, installed_rev), (offered_run, offered_rev), expected) in [
        ((142, 1), (142, 2), State::Available),
        ((142, 2), (142, 2), State::Current),
        ((142, 2), (142, 1), State::Current),
        ((142, 2), (143, 1), State::Available),
        ((143, 1), (142, 2), State::Current),
    ] {
        let have = format!("0.4.4nightly.20261210.{installed_run}-{installed_rev}");
        let offered = format!("0.4.4nightly.20261210.{offered_run}-{offered_rev}");
        let version = format!("0.4.4-nightly.20261210.{offered_run}");
        let name = format!("flea-nightly-{offered}-{ARCH}.pkg.tar.zst");
        let release = declared_package(&version, &name);
        let result = from_release(
            Kind::PacmanNightly,
            Some(have),
            Channel::Nightly,
            false,
            release,
        );
        assert_eq!(
            result.state, expected,
            "run {installed_run} revision {installed_rev} to {offered}"
        );
        assert_eq!(result.latest.as_deref(), Some(offered.as_str()));
    }
}

#[test]
fn update_hash_named_nightlies_can_be_offered_to_both_managed_install_kinds() {
    use super::super::{from_release, Kind, State};

    const OFFER: &str = "0.4.4-nightly.20261210.abcdef0";
    const PACKAGE_OFFER: &str = "0.4.4nightly.20261210.abcdef0-2";
    let package = format!("flea-nightly-{PACKAGE_OFFER}-{ARCH}.pkg.tar.zst");
    let input = fixture().replace(VERSION, OFFER);
    for (kind, installed, release, latest) in [
        (
            Kind::Standalone,
            "0.4.4-nightly.20261210.1234567",
            tarball(input.as_bytes()).unwrap(),
            OFFER,
        ),
        (
            Kind::PacmanNightly,
            "0.4.4nightly.20261210.abcdef0-1",
            declared_package(OFFER, &package),
            PACKAGE_OFFER,
        ),
    ] {
        let result = from_release(
            kind,
            Some(installed.into()),
            Channel::Nightly,
            false,
            release,
        );
        assert_eq!(result.state, State::Available);
        assert_eq!(result.latest.as_deref(), Some(latest));
    }
}
