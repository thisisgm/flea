use super::*;
use crate::backend::testdir::TestDir;
use std::path::Path;
use std::process::Command;

const PKG_VERSION: &str = "1.2.3";
const NIGHTLY: &str = "1.2.3-nightly.20261210.142";
const SHA: &str = "6aacebfcb123";

#[test]
fn resolves_unstamped_metadata() {
    assert_eq!(
        resolve_metadata(PKG_VERSION, None, None, None),
        Ok(Metadata {
            version: PKG_VERSION,
            channel: ReleaseChannel::Stable,
            sha: None,
        }),
    );
    assert_eq!(
        resolve_metadata(PKG_VERSION, None, Some("nightly"), None),
        Err(StampError::ChannelMismatch),
    );
    assert_eq!(
        resolve_metadata(PKG_VERSION, None, Some("stable"), None),
        Ok(Metadata {
            version: PKG_VERSION,
            channel: ReleaseChannel::Stable,
            sha: None,
        }),
    );
}

#[test]
fn resolves_valid_stamps() {
    for (version, channel, expected_channel) in [
        (PKG_VERSION, None, ReleaseChannel::Stable),
        (PKG_VERSION, Some("stable"), ReleaseChannel::Stable),
        (NIGHTLY, None, ReleaseChannel::Nightly),
        (NIGHTLY, Some("nightly"), ReleaseChannel::Nightly),
        (
            "1.2.3-nightly.20261210.abcdef0",
            None,
            ReleaseChannel::Nightly,
        ),
        (
            "1.2.3-nightly.20261210.ABCDEF0",
            None,
            ReleaseChannel::Nightly,
        ),
    ] {
        for sha in [Some(SHA), Some("abcdef0"), None] {
            assert_eq!(
                resolve_metadata(PKG_VERSION, Some(version), channel, sha),
                Ok(Metadata {
                    version,
                    channel: expected_channel,
                    sha
                }),
            );
        }
    }
}

#[test]
fn rejects_inconsistent_version_and_channel_stamps() {
    for (version, channel) in [(NIGHTLY, "stable"), (PKG_VERSION, "nightly")] {
        assert_eq!(
            resolve_metadata(PKG_VERSION, Some(version), Some(channel), None),
            Err(StampError::ChannelMismatch),
        );
    }
    for version in ["1.2.4", "1.2.4-nightly.20261210.142", "1.2.30"] {
        assert_eq!(
            resolve_metadata(PKG_VERSION, Some(version), None, None),
            Err(StampError::VersionBase),
        );
    }
}

#[test]
fn rejects_malformed_stamps() {
    for version in [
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
        assert_eq!(
            resolve_metadata(PKG_VERSION, Some(version), None, None),
            Err(StampError::VersionSyntax),
            "{version:?}",
        );
    }
    for channel in ["", "other", " nightly ", "n\u{ed}ghtly"] {
        assert_eq!(
            resolve_metadata(PKG_VERSION, None, Some(channel), None),
            Err(StampError::ChannelSyntax),
            "{channel:?}",
        );
    }
    for sha in [
        "",
        "abcdef",
        "12345678",
        "ABCDEF0",
        "6aacebfcb12z",
        " abcdef0 ",
        "abcde\u{e9}",
    ] {
        assert_eq!(
            resolve_metadata(PKG_VERSION, None, None, Some(sha)),
            Err(StampError::ShaSyntax),
            "{sha:?}",
        );
    }
}

fn rustc(scratch: &TestDir, version: Option<&str>, channel: Option<&str>, sha: &str) -> Command {
    let mut command = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()));
    command
        .arg("--edition=2021")
        .env("TMPDIR", scratch.path())
        .env("CARGO_PKG_VERSION", PKG_VERSION)
        .env("FLEA_RELEASE_SHA", sha)
        .env_remove("FLEA_RELEASE_VERSION")
        .env_remove("FLEA_RELEASE_CHANNEL");
    if let Some(version) = version {
        command.env("FLEA_RELEASE_VERSION", version);
    }
    if let Some(channel) = channel {
        command.env("FLEA_RELEASE_CHANNEL", channel);
    }
    command
}

#[test]
fn rustc_accepts_stamps_and_bakes_in_exact_metadata() {
    let scratch = TestDir::new("build-info-rustc-values");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/build_info.rs");
    let driver = scratch.file(
        "driver.rs",
        &format!(
            r#"#[path = {source:?}]
mod build_info;
fn main() {{
    println!("{{}}\n{{}}\n{{}}", build_info::version(), build_info::channel(),
        build_info::build_sha().expect("stamped SHA"));
}}
"#
        ),
    );
    for (version, channel, expected_channel, sha) in [
        (PKG_VERSION, Some("stable"), "stable", "abcdef0"),
        (NIGHTLY, Some("nightly"), "nightly", SHA),
        (NIGHTLY, None, "nightly", "123abcd"),
    ] {
        let executable = scratch.join("metadata");
        let build = rustc(&scratch, Some(version), channel, sha)
            .arg(&driver)
            .arg("-o")
            .arg(&executable)
            .output()
            .expect("run rustc");
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let output = Command::new(executable)
            .output()
            .expect("run metadata fixture");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.stdout,
            format!("{version}\n{expected_channel}\n{sha}\n").as_bytes()
        );
    }
}

#[test]
fn rustc_rejects_bad_stamps_at_compile_time() {
    let scratch = TestDir::new("build-info-rustc-errors");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/build_info.rs");
    for (version, channel, sha, diagnostic) in [
        (
            Some("1.2"),
            None,
            SHA,
            "invalid FLEA_RELEASE_VERSION: expected X.Y.Z",
        ),
        (
            Some(PKG_VERSION),
            Some("other"),
            SHA,
            "invalid FLEA_RELEASE_CHANNEL: expected stable or nightly",
        ),
        (
            Some(PKG_VERSION),
            None,
            "abcdef",
            "invalid FLEA_RELEASE_SHA",
        ),
        (
            Some(PKG_VERSION),
            None,
            "ABCDEF0",
            "invalid FLEA_RELEASE_SHA",
        ),
        (
            Some(PKG_VERSION),
            None,
            "abcdefg",
            "invalid FLEA_RELEASE_SHA",
        ),
        (
            Some(NIGHTLY),
            Some("stable"),
            SHA,
            "FLEA_RELEASE_CHANNEL disagrees with FLEA_RELEASE_VERSION",
        ),
        (
            Some(PKG_VERSION),
            Some("nightly"),
            SHA,
            "FLEA_RELEASE_CHANNEL disagrees with FLEA_RELEASE_VERSION",
        ),
        (
            None,
            Some("nightly"),
            SHA,
            "FLEA_RELEASE_CHANNEL disagrees with FLEA_RELEASE_VERSION",
        ),
        (
            Some("1.2.4"),
            None,
            SHA,
            "invalid FLEA_RELEASE_VERSION: base must match CARGO_PKG_VERSION",
        ),
        (
            Some("1.2.4-nightly.20261210.142"),
            None,
            SHA,
            "invalid FLEA_RELEASE_VERSION: base must match CARGO_PKG_VERSION",
        ),
    ] {
        let output = rustc(&scratch, version, channel, sha)
            .args([
                "--crate-type=lib",
                "--emit=metadata",
                "--error-format=short",
            ])
            .arg(&source)
            .arg("-o")
            .arg(scratch.join("invalid.rmeta"))
            .output()
            .expect("run rustc");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "{version:?}, {channel:?}, {sha:?}"
        );
        assert!(
            stderr.contains("E0080") && stderr.contains(diagnostic),
            "{stderr}"
        );
    }
}
