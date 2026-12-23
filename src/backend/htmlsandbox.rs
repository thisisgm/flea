use super::sandbox::{bwrap_flags, limit_files, BWRAP, CPU_SECONDS, PRLIMIT};
use flea::bytename::ExactText as _;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

#[path = "htmlassets.rs"]
pub mod assets;
use assets::Asset;

// The tallest and widest page is 125 MiB of raw pixels, so no picture the helper writes comes near this. bwrap's copies are held to it too,
// far above what the scan lets a page's files add up to, so one still being written when the page is drawn does not end the whole render.
const FILE_BYTES: u64 = 256 * 1_048_576;
// fcntl(2) F_SETFD.
const F_SETFD: i32 = 2;

unsafe extern "C" {
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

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
        // Copied from the descriptor the scan checked, never opened again by name, so a link swapped in since leads nowhere.
        argv.extend([
            "--ro-bind-data".to_string(),
            asset.held.as_raw_fd().to_string(),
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

// Lets this one child inherit the descriptors its argv names; bwrap closes each once copied. The assets must outlive the spawn.
pub fn lend_assets(cmd: &mut Command, assets: &[Asset]) {
    let fds: Vec<i32> = assets.iter().map(|asset| asset.held.as_raw_fd()).collect();
    // SAFETY: the hook runs between fork and exec and makes only fcntl calls, on descriptors the parent still holds.
    unsafe {
        cmd.pre_exec(move || {
            for fd in &fds {
                if fcntl(*fd, F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

#[cfg(test)]
#[path = "htmlsandbox_tests.rs"]
mod tests;
