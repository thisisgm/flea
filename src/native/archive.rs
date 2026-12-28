//! Archives through libarchive's `tar`, which Windows 10 and later and macOS both ship.
use super::platform::{Os, Platform};
use super::wire::Out;
use crate::json::escape;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn formats() -> &'static str {
    if Os::find_program("tar").is_some() {
        r#"{"t":"formats","archive":["zip","tar","tar.gz"],"convert":false,"extract":{"archive":true,"sevenZip":true,"zip":true}}"#
    } else {
        r#"{"t":"formats","archive":[],"convert":false,"extract":{"archive":false,"sevenZip":false,"zip":false}}"#
    }
}

pub enum Work {
    Extract {
        archive: PathBuf,
        dest: PathBuf,
    },
    Compress {
        sources: Vec<PathBuf>,
        format: String,
        dest: PathBuf,
    },
}

pub fn refuse(out: &Out, id: u64, error: &str) {
    out.line(format!(
        r#"{{"t":"archivedone","id":{id},"ok":false,"verified":true,"err":"{}"}}"#,
        escape(error)
    ));
}

impl Work {
    pub fn announce(&self, out: &Out, id: u64) {
        out.line(format!(r#"{{"t":"archivestarted","id":{id}}}"#));
        if let Self::Extract { .. } = self {
            out.line(format!(r#"{{"t":"extractstarted","id":{id}}}"#));
        }
    }

    /// Answers whether anything on disk changed.
    pub fn run(self, out: &Out, id: u64) -> bool {
        let fields = match &self {
            Self::Extract { archive, dest } => extract(archive, dest).map(|()| {
                let dest = escape(&Os::to_wire(dest));
                format!(
                    r#","path":"{}","dest":"{dest}","landed":"{dest}""#,
                    escape(&Os::to_wire(archive))
                )
            }),
            Self::Compress {
                sources,
                format,
                dest,
            } => compress(sources, format, dest).map(|()| String::new()),
        };
        match fields {
            Ok(fields) => {
                out.line(format!(
                    r#"{{"t":"archivedone","id":{id},"ok":true,"verified":true,"err":""{fields}}}"#
                ));
                true
            }
            Err(error) => {
                refuse(out, id, &error);
                false
            }
        }
    }
}

fn tar() -> Result<Command, String> {
    Os::find_program("tar")
        .map(Os::quiet)
        .ok_or_else(|| "tar was not found on this computer".into())
}

fn finish(mut command: Command, what: &str) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|e| format!("tar did not start: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if said.is_empty() {
        format!("{what} failed ({})", output.status)
    } else {
        said
    })
}

fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    if !archive.is_file() {
        return Err(format!("Archive not found: {}", archive.display()));
    }
    fs::create_dir_all(dest).map_err(|e| format!("Could not create destination: {e}"))?;
    let mut command = tar()?;
    command.arg("-xf").arg(archive).arg("-C").arg(dest);
    finish(command, "Extraction")
}

fn compress(sources: &[PathBuf], format: &str, dest: &Path) -> Result<(), String> {
    let parent = sources
        .first()
        .and_then(|p| p.parent())
        .ok_or("Items must be inside a folder")?;
    if sources.iter().any(|source| source.parent() != Some(parent)) {
        return Err("Items to compress must be in one folder".into());
    }
    let mut command = tar()?;
    match format {
        "tar.gz" | "tgz" => command.arg("-czf"),
        "tar" => command.arg("-cf"),
        // -a reads the format from the destination's extension.
        _ => command.args(["-a", "-cf"]),
    };
    command.arg(dest).arg("-C").arg(parent);
    // A file may be named like an option, so names only follow the end of them.
    command
        .arg("--")
        .args(sources.iter().filter_map(|source| source.file_name()));
    finish(command, "Compression")
}

pub fn is_archive(name: &str) -> bool {
    const ENDS: &[&str] = &[
        ".zip", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tar.zst", ".7z", ".rar",
    ];
    let name = name.to_ascii_lowercase();
    ENDS.iter().any(|end| name.ends_with(end))
}

/// How many entries an archive holds, and the first of them as `{"n":..,"d":..}`.
pub fn entries(path: &Path) -> Option<(usize, Vec<String>)> {
    let output = tar().ok()?.arg("-tf").arg(path).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let listed = String::from_utf8_lossy(&output.stdout);
    let lines = || {
        listed
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    let first = lines()
        .take(48)
        .map(|line| {
            let name = line.trim_end_matches(['/', '\\']);
            format!(
                r#"{{"n":"{}","d":{}}}"#,
                escape(name),
                name.len() != line.len()
            )
        })
        .collect();
    Some((lines().count(), first))
}
