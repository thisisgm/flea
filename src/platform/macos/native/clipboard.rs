//! macOS clipboard access via native `pbcopy`/`pbpaste` and `osascript` (zero extra crate deps).
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub fn files() -> Option<(bool, Vec<PathBuf>)> {
    let out = Command::new("pbpaste").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let paths: Vec<PathBuf> = text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .map(PathBuf::from)
        .filter(|path| path.symlink_metadata().is_ok())
        .collect();
    (!paths.is_empty()).then_some((false, paths))
}

pub fn set_files(_cut: bool, paths: &[PathBuf]) -> Result<(), String> {
    let body: String = paths
        .iter()
        .map(|p| p.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n");
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(body.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("pbcopy failed".into())
    }
}

pub fn clear() {
    let _ = set_files(false, &[]);
}
