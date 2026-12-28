//! `flea --update`: whether the rolling release is newer than this build.
use super::platform::{Os, Platform};
use super::wire::text;
use crate::jsondoc;

const REPOSITORY: &str = "obuntu-os/flea";

fn extract_commit_from_body(body: &str) -> Option<String> {
    let idx = body.find('@')?;
    let rest = body[idx + 1..].trim_start();
    let sha: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    (sha.len() >= 7 && sha.len() <= 40).then_some(sha.to_ascii_lowercase())
}

pub fn run(check: bool) -> i32 {
    if !check {
        return i32::from(!Os::open_url(&format!(
            "https://github.com/{REPOSITORY}/releases/tag/{}",
            Os::RELEASE
        )));
    }

    let pkg_ver = env!("CARGO_PKG_VERSION");
    let local_commit = option_env!("FLEA_BUILD_COMMIT")
        .unwrap_or("unknown")
        .to_ascii_lowercase();
    let local_date = option_env!("FLEA_BUILD_DATE").unwrap_or("2026-01-01");
    let installed_label = if local_commit != "unknown" && local_commit.len() >= 7 {
        format!("{pkg_ver}-{}", &local_commit[..7])
    } else {
        pkg_ver.to_string()
    };

    let output = Os::quiet("curl")
        .args([
            "-fsSL",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: flea",
            &format!(
                "https://api.github.com/repos/{REPOSITORY}/releases/tags/{}",
                Os::RELEASE
            ),
        ])
        .output();

    let Ok(out) = output else {
        println!("failed release {installed_label} -");
        return 0;
    };
    if !out.status.success() {
        println!("failed release {installed_label} -");
        return 0;
    }
    let body_text = String::from_utf8_lossy(&out.stdout);
    let Ok(doc) = jsondoc::parse(&body_text) else {
        println!("failed release {installed_label} -");
        return 0;
    };
    let release_body = text(&doc, "body").unwrap_or("");
    let published = text(&doc, "published_at").unwrap_or("");
    let published_date = published.get(..10).unwrap_or(local_date);

    if let Some(remote_sha) = extract_commit_from_body(release_body) {
        let same = local_commit != "unknown"
            && (remote_sha.starts_with(&local_commit) || local_commit.starts_with(&remote_sha));
        let remote_short = &remote_sha[..remote_sha.len().min(7)];
        let remote_label = format!("{pkg_ver}-{remote_short}");
        if same || published_date < local_date {
            println!("current release {installed_label} {remote_label}");
        } else {
            println!("available release {installed_label} {remote_label}");
        }
    } else if published_date > local_date {
        println!("available release {installed_label} {pkg_ver}-{published_date}");
    } else {
        println!("current release {installed_label} {installed_label}");
    }
    0
}
