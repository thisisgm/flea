use flea::bytename::ExactText as _;
use std::path::Path;
use super::sandbox::{bwrap_flags, limit_files, BWRAP, CPU_SECONDS, PRLIMIT};

#[path = "htmlassets.rs"]
pub mod assets;
use assets::Asset;

// The tallest and widest page is 125 MiB of raw pixels, so no picture the helper writes comes near this.
const FILE_BYTES: u64 = 256 * 1_048_576;

// Chromium reserves large virtual ranges, so this still-image helper keeps the CPU cap without an address-space cap.
// The page's folder is never mounted: /page holds the page's own copy and the assets it names, so nothing beside them can be read.
pub fn wrap_html(inner: &[String], page: &Path, writable: &Path, assets: &[Asset]) -> Vec<String> {
    let mut argv = vec![
        PRLIMIT.to_string(),
        format!("--cpu={CPU_SECONDS}"),
        BWRAP.to_string(),
    ];
    argv.extend(bwrap_flags().into_iter().map(|flag| flag.to_string()));
    argv.extend([
        "--bind".to_string(),
        writable.exact_text().into_owned(),
        "/output".to_string(),
    ]);
    let in_page = Path::new("/page");
    for asset in assets {
        // A file that went since the scan is left out, as it would be on any other page.
        argv.extend([
            "--ro-bind-try".to_string(),
            asset.file.exact_text().into_owned(),
            in_page.join(&asset.at).exact_text().into_owned(),
        ]);
    }
    let confined = writable.join("input.html");
    let destination = in_page.join(page.file_name().unwrap_or_default());
    argv.extend([
        "--ro-bind".to_string(),
        confined.exact_text().into_owned(),
        destination.exact_text().into_owned(),
    ]);
    for (name, value) in [
        ("QT_QPA_PLATFORM", "offscreen"),
        ("QT_QPA_PLATFORMTHEME", "generic"),
        ("HOME", "/tmp"),
        ("QT_FORCE_STDERR_LOGGING", "1"),
        ("QTWEBENGINE_REMOTE_DEBUGGING", "127.0.0.1:9222"),
    ] {
        argv.extend(["--setenv".to_string(), name.to_string(), value.to_string()]);
    }
    argv.extend_from_slice(inner);
    limit_files(argv, FILE_BYTES)
}
