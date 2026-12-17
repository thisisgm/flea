use super::{confined_image, directory_fd, image, probe, valid_value};
use std::{
    fs::File,
    io,
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const DESKTOP: &str = "Desktop Entry";
const GIO_DEADLINE: Duration = Duration::from_millis(120);
const GIO_OUTPUT_LIMIT: usize = 8192;
const GIO_READ_CHUNK: usize = 1024;

fn local_folder(path: &Path, mounts: &probe::LocalMounts) -> Option<(File, PathBuf)> {
    mounts.for_path(path)?;
    // Drop trailing separators and "." so O_NOFOLLOW also guards those spellings.
    let path: PathBuf = path.components().collect();
    let folder = directory_fd::open(&path).ok()?;
    let real = PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()))
        .read_link()
        .ok()?;
    mounts.for_path(&real)?;
    Some((folder, real))
}

pub fn can_edit_directory(path: &Path) -> bool {
    probe::bounded(path, probe::Probe::WriteAccess, |path, mounts| {
        let (folder, _) = local_folder(&path, &mounts)?;
        // SAFETY: folder holds the open directory descriptor and the name is static.
        Some(unsafe {
            libc::faccessat(
                folder.as_raw_fd(),
                c".".as_ptr(),
                libc::W_OK | libc::X_OK,
                0,
            ) == 0
        })
    })
    .unwrap_or(false)
}

fn directory_value(text: &str) -> Option<&str> {
    crate::desktop_ini::entries(text)
        .find(|(section, key, _)| *section == DESKTOP && *key == "Icon")
        .map(|(_, _, value)| value)
}

fn normalize(root: &Path, value: &str) -> Option<String> {
    if value.starts_with("file://") {
        let uri = value
            .strip_prefix("file://localhost")
            .map(|path| format!("file://{path}"));
        let decoded = crate::ui_logic_context_menus::places::decode_file_uri(
            uri.as_deref().unwrap_or(value),
        )?;
        return (Path::new(&decoded).is_absolute() && valid_value(&decoded)).then_some(decoded);
    }
    let path = Path::new(value);
    if path.is_relative() && image(path) {
        if let Some(relative) =
            confined_image(root, path).and_then(|path| path.into_os_string().into_string().ok())
        {
            return Some(relative);
        }
        return None;
    }
    valid_value(value).then(|| value.to_owned())
}

pub fn folder_icon(path: &Path) -> Option<String> {
    probe_folder_icon(path).flatten()
}

pub fn probe_folder_icon(path: &Path) -> Option<Option<String>> {
    match probe::bounded_outcome(path, probe::Probe::Icon, |path, mounts| {
        let (folder, real) = local_folder(&path, &mounts)?;
        if let Ok(snapshot) = directory_fd::read(&folder) {
            if let Some(icon) =
                directory_value(&snapshot.body).and_then(|value| normalize(&real, value))
            {
                return Some(icon);
            }
        }
        query_gio(&real)
    }) {
        probe::ProbeOutcome::Done(icon) => Some(icon),
        probe::ProbeOutcome::Deferred => None,
    }
}

fn query_gio(real: &Path) -> Option<String> {
    let deadline = Instant::now() + GIO_DEADLINE;
    let child = Command::new("gio")
        .args([
            "info",
            "-a",
            "metadata::custom-icon,metadata::custom-icon-name",
            "--",
        ])
        .arg(real)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let (bytes, status) =
        crate::child_output::capture(child, deadline, GIO_OUTPUT_LIMIT, &mut [0; GIO_READ_CHUNK])
            .ok()?;
    status.success().then_some(())?;
    gio_icon(real, std::str::from_utf8(&bytes).ok()?)
}

// Sample: "  metadata::custom-icon: file:///tmp/Folder.png\n  metadata::custom-icon-name: star".
fn gio_icon(root: &Path, text: &str) -> Option<String> {
    let attr = |name| {
        text.lines().find_map(|line| {
            let (key, value) = line.trim_start().split_once(": ")?;
            (key == name).then_some(value)
        })
    };
    attr("metadata::custom-icon")
        .and_then(|value| normalize(root, value))
        .or_else(|| attr("metadata::custom-icon-name").and_then(|value| normalize(root, value)))
}

pub(super) fn edit(path: &Path, value: Option<&str>) -> io::Result<()> {
    let mounts = probe::LocalMounts::cached().ok_or(io::ErrorKind::PermissionDenied)?;
    let (folder, _) = local_folder(path, &mounts).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Cannot open a writable local folder",
        )
    })?;
    let before = directory_fd::read(&folder)?;
    let edited = edit_body(&before.body, value);
    directory_fd::replace(&folder, before, &edited)
}

// Sample: "[Desktop Entry]\nName=Work\nIcon=folder\n" retains Name when replacing or removing Icon.
fn edit_body(body: &str, value: Option<&str>) -> String {
    let newline = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let mut output = String::new();
    let mut desktop = false;
    let mut emitted = false;
    let append_icon = |output: &mut String| {
        if let Some(value) = value {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push_str(newline);
            }
            output.push_str("Icon=");
            output.push_str(value);
            output.push_str(newline);
        }
    };
    for line in body.split_inclusive('\n') {
        let key = line.trim();
        if let Some(section) = key.strip_prefix('[').and_then(|key| key.strip_suffix(']')) {
            desktop = section == DESKTOP;
            output.push_str(line);
            if desktop && !emitted {
                append_icon(&mut output);
                emitted = true;
            }
        } else if !desktop
            || !key
                .split_once('=')
                .is_some_and(|(key, _)| key.trim() == "Icon")
        {
            output.push_str(line);
        }
    }
    if !emitted && value.is_some() {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push_str(newline);
        }
        output.push_str("[Desktop Entry]");
        output.push_str(newline);
        append_icon(&mut output);
    }
    output
}

#[cfg(test)]
#[path = "directory_tests.rs"]
mod tests;
