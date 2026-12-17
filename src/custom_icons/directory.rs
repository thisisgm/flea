use super::{confined_image, image, valid_value};
use crate::{
    backend::{netfs, regfile},
    oflags::O_NOFOLLOW,
};
use std::{
    fs,
    io::{self, Read},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const LIMIT: u64 = 4096;
const DESKTOP: &str = "Desktop Entry";

fn local_folder(path: &Path) -> Option<std::path::PathBuf> {
    let mounts = fs::read_to_string("/proc/self/mountinfo").ok()?;
    if !path.is_absolute() || mounts.is_empty() || remote(path, &mounts) {
        return None;
    }
    if !fs::symlink_metadata(path).ok()?.is_dir() {
        return None;
    }
    let real = path.canonicalize().ok()?;
    (!remote(&real, &mounts)).then_some(real)
}

fn remote(path: &Path, mounts: &str) -> bool {
    crate::ui_logic_device_rail::mounts::under_gvfs(&crate::bytename::path_text(path))
        || mounts
            .lines()
            .filter_map(crate::mount_fields::parse_line)
            .filter(|(point, _, _, _)| path.starts_with(point))
            .max_by_key(|(point, _, _, _)| point.components().count())
            .is_none_or(|(_, kind, _, _)| netfs::can_wedge(&kind))
}

pub fn can_edit_directory(path: &Path) -> bool {
    let Some(real) = local_folder(path) else {
        return false;
    };
    let Ok(real) = std::ffi::CString::new(real.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    extern "C" {
        fn access(path: *const std::ffi::c_char, mode: std::ffi::c_int) -> std::ffi::c_int;
    }
    const WRITE_AND_SEARCH: std::ffi::c_int = 3;
    // SAFETY: real is a live NUL-terminated path for the duration of access.
    unsafe { access(real.as_ptr(), WRITE_AND_SEARCH) == 0 }
}

fn read(path: &Path) -> io::Result<(String, u32)> {
    let (file, metadata) = regfile::open_if_regular_with_meta(path, O_NOFOLLOW)?;
    let mut text = String::new();
    if metadata.len() > LIMIT || file.take(LIMIT + 1).read_to_string(&mut text)? as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized .directory",
        ));
    }
    Ok((text, metadata.mode() & 0o777))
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
    let real = local_folder(path)?;
    if let Ok((text, _)) = read(&real.join(".directory")) {
        if let Some(icon) = directory_value(&text).and_then(|value| normalize(&real, value)) {
            return Some(icon);
        }
    }
    let deadline = Instant::now() + Duration::from_millis(120);
    let child = Command::new("gio")
        .args([
            "info",
            "-a",
            "metadata::custom-icon,metadata::custom-icon-name",
            "--",
        ])
        .arg(&real)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let (bytes, status) =
        crate::child_output::capture(child, deadline, 8192, &mut [0; 1024]).ok()?;
    status.success().then_some(())?;
    gio_icon(&real, std::str::from_utf8(&bytes).ok()?)
}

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
    let real = local_folder(path).ok_or(io::ErrorKind::PermissionDenied)?;
    let dest = real.join(".directory");
    let (body, mode) = match read(&dest) {
        Ok(existing) => existing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => (String::new(), 0o644),
        Err(error) => return Err(error),
    };
    let edited = edit_body(&body, value);
    if edited.len() as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized .directory",
        ));
    }
    if edited != body {
        super::overrides::atomic(&dest, mode, &edited)?;
    }
    Ok(())
}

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
