// Low-level file safety, undo record persistence, locking and helper invocation for omarchyicons.
use super::state::PENDING_MARK;
use super::templates::{write_new, Scratch};
use super::{FILE_MODE, HELPER, ICON_FILE, LOGO_FILE, MARK, RECORD_MAX, SETS};
use crate::backend::locale::command;
use crate::backend::regfile::open_if_regular_with_meta;
use crate::claims::shown_path;
use crate::error::io_message;
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

pub(super) const ICONS_DEFAULT_BUDGET: Duration = Duration::from_secs(10);
const ICONS_CLEANUP_MARGIN: Duration = Duration::from_secs(1);
const MIN_REVERSIBLE_WINDOW: Duration = Duration::from_millis(1500);
const ICONS_STDOUT_MAX: usize = 64 * 1024;
const ICONS_STDERR_CAPTURE_MAX: usize = 16 * 1024;
const ICONS_STDERR_FORWARD_MAX: usize = 4 * 1024;

pub(super) fn ensure_reversible_window(deadline: Instant) -> Result<(), String> {
    if deadline.saturating_duration_since(Instant::now()) < MIN_REVERSIBLE_WINDOW {
        return Err(
            "icons: templates were not changed because too little time remained to redraw and roll back."
                .to_string(),
        );
    }
    Ok(())
}

pub(super) fn helper_deadline(deadline: Instant) -> Instant {
    deadline
        .checked_sub(ICONS_CLEANUP_MARGIN)
        .unwrap_or(deadline)
}

pub(super) fn check_existing_dir(dir: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_dir() => Ok(true),
        Ok(_) => Err(format!("icons: {} is not a directory", shown_path(dir))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(icon_err(dir, "inspected", &e)),
    }
}

pub(super) fn prune_empty_dirs(user_root: &Path, sets: &[&str]) {
    for set in sets {
        let _ = fs::remove_dir(user_root.join(set));
    }
    let _ = fs::remove_dir(user_root);
}

pub(super) struct StatePath {
    pub(super) anchored: PathBuf,
    pub(super) shown: PathBuf,
}

// Sample input: papercraft/com.thisisgm.flea.svg.tpl e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
pub(super) fn read_record(record: &StatePath) -> Result<Option<BTreeMap<String, String>>, String> {
    match read_entries(record, MARK)? {
        Some(entries) if entries.is_empty() => Err(format!(
            "icons: {} contains no recorded templates",
            shown_path(&record.shown)
        )),
        entries => Ok(entries),
    }
}

// The templates a cut-off run announced; a marker Flea cannot read announces none, so it claims no file.
pub(super) fn read_intent(pending: &StatePath) -> BTreeMap<String, String> {
    read_entries(pending, PENDING_MARK)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn read_entries(
    record: &StatePath,
    mark: &str,
) -> Result<Option<BTreeMap<String, String>>, String> {
    let shown = &record.shown;
    let invalid = |reason| format!("icons: {} {reason}", shown_path(shown));
    match record.anchored.symlink_metadata() {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(invalid("is not a regular file")),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(icon_err(shown, "read", &e)),
    }
    let (file, meta) = open_if_regular_with_meta(&record.anchored, O_NOFOLLOW)
        .map_err(|e| icon_err(shown, "read", &e))?;
    let mut text = String::new();
    if meta.len() > RECORD_MAX
        || file
            .take(RECORD_MAX + 1)
            .read_to_string(&mut text)
            .map_err(|e| icon_err(shown, "read", &e))? as u64
            > RECORD_MAX
    {
        return Err(invalid("is larger than the icon record size limit"));
    }
    let mut lines = text.split_terminator('\n');
    if lines.next() != Some(mark) {
        return Err(invalid("was not written by flea --default"));
    }
    let mut map = BTreeMap::new();
    for line in lines {
        let Some((rel, hash)) = line.split_once(' ') else {
            return Err(invalid("contains a malformed record line"));
        };
        if split_rel(rel).is_none()
            || !is_sha256_hex(hash)
            || map.insert(rel.to_string(), hash.to_string()).is_some()
        {
            return Err(invalid("contains an invalid icon record entry"));
        }
    }
    Ok(Some(map))
}

pub(super) fn store_record(
    record: &StatePath,
    entries: &BTreeMap<String, String>,
    exists: bool,
) -> Result<(), String> {
    if entries.is_empty() {
        return record.clear();
    }
    store_entries(record, MARK, entries, exists)
}

pub(super) fn store_intent(
    pending: &StatePath,
    entries: &BTreeMap<String, String>,
    exists: bool,
) -> Result<(), String> {
    store_entries(pending, PENDING_MARK, entries, exists)
}

fn store_entries(
    record: &StatePath,
    mark: &str,
    entries: &BTreeMap<String, String>,
    exists: bool,
) -> Result<(), String> {
    let mut text = String::from(mark);
    text.push('\n');
    for (rel, hash) in entries {
        text.push_str(rel);
        text.push(' ');
        text.push_str(hash);
        text.push('\n');
    }
    let (path, shown) = (&record.anchored, &record.shown);
    let Some((dir, shown_dir)) = path.parent().zip(shown.parent()) else {
        return Err(format!("icons: no parent for {}", shown_path(shown)));
    };
    let scratch = Scratch::new(dir, shown_dir)?;
    let staged = scratch.0.join("replacement");
    File::options()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(&staged)
        .map_err(|e| icon_err(shown, "written", &e))?
        .write_all(text.as_bytes())
        .map_err(|e| icon_err(shown, "written", &e))?;
    let result = if exists {
        fs::rename(&staged, path)
    } else {
        flea::executable_file::rename_new(&staged, path)
    };
    result.map_err(|e| icon_err(shown, "written", &e))
}

pub(super) fn rollback_release(removed: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    let mut errs = Vec::new();
    for (path, bytes) in removed.iter().rev() {
        if let Some(parent) = path.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            errs.push(icon_err(parent, "created", &e));
            continue;
        }
        if let Err(e) = write_new(path, bytes) {
            errs.push(e);
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}

pub(super) fn combine_rollback(error: String, rollback: Result<(), String>) -> String {
    match rollback {
        Ok(()) => error,
        Err(rb_err) => format!("{error}; rollback failed: {rb_err}"),
    }
}

pub(super) fn split_rel(rel: &str) -> Option<(&str, &str)> {
    let (set, file) = rel.split_once('/')?;
    if SETS.contains(&set) && (file == ICON_FILE || file == LOGO_FILE) {
        Some((set, file))
    } else {
        None
    }
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn program_exists(program: &Path) -> bool {
    let is_exec = |p: &Path| {
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.components().count() > 1 {
        return is_exec(program);
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .any(|dir| is_exec(&dir.join(program)))
}

#[cfg(test)]
pub(super) fn run_helper(program: &Path, omarchy_root: &Path) -> Result<Option<()>, String> {
    run_helper_before(
        program,
        omarchy_root,
        Instant::now() + ICONS_DEFAULT_BUDGET,
    )
}

pub(super) fn run_helper_before(
    program: &Path,
    omarchy_root: &Path,
    deadline: Instant,
) -> Result<Option<()>, String> {
    if Instant::now() >= deadline {
        return Err(format!("icons: {HELPER} timed out"));
    }
    let child = match command(program)
        .env("OMARCHY_PATH", omarchy_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("icons: {HELPER} could not run: {}", io_message(&e))),
    };
    let out = match flea::child_output::capture_output(
        child,
        deadline,
        [ICONS_STDOUT_MAX, ICONS_STDERR_CAPTURE_MAX],
    ) {
        Ok(out) => out,
        Err(e) if e.kind() == ErrorKind::TimedOut => {
            return Err(format!("icons: {HELPER} timed out"));
        }
        Err(e) if e.kind() == ErrorKind::InvalidData => {
            return Err(format!("icons: {HELPER} output exceeded limit"));
        }
        Err(e) => {
            return Err(format!(
                "icons: {HELPER} could not finish: {}",
                io_message(&e)
            ));
        }
    };
    let mut rem = ICONS_STDERR_FORWARD_MAX;
    super::super::mime::forward_stderr_bounded(&out.stderr, &mut rem, &mut std::io::stderr());
    if out.status.success() {
        Ok(Some(()))
    } else {
        Err(format!("icons: {HELPER} could not finish ({})", out.status))
    }
}

pub(super) fn lock_state(dir: &Path, deadline: Instant) -> Result<File, String> {
    lock_state_dir(dir, true, deadline)?
        .ok_or_else(|| icon_err(dir, "locked", &io::Error::from(ErrorKind::NotFound)))
}

pub(super) fn lock_state_if_present(dir: &Path, deadline: Instant) -> Result<Option<File>, String> {
    lock_state_dir(dir, false, deadline)
}

fn dir_fd_path(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

pub(super) fn state_file(lock: &File, dir: &Path, name: &str) -> StatePath {
    StatePath {
        anchored: dir_fd_path(lock).join(name),
        shown: dir.join(name),
    }
}

fn lock_state_dir(dir: &Path, create: bool, deadline: Instant) -> Result<Option<File>, String> {
    let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let leaf = dir
        .file_name()
        .ok_or_else(|| format!("icons: invalid state directory {}", shown_path(dir)))?;
    if create {
        fs::create_dir_all(parent).map_err(|e| icon_err(parent, "created", &e))?;
    }
    let mut options = File::options();
    options.read(true);
    let opened_parent = match options.custom_flags(O_DIRECTORY).open(parent) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound && !create => return Ok(None),
        Err(e) => return Err(icon_err(parent, "locked", &e)),
    };
    let state_path = dir_fd_path(&opened_parent).join(leaf);
    if create {
        match fs::create_dir(&state_path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(icon_err(dir, "created", &e)),
        }
    }
    match options
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(&state_path)
    {
        Ok(file) => {
            super::super::lock_file_before(&file, deadline)
                .map_err(|e| icon_err(dir, "locked", &e))?;
            Ok(Some(file))
        }
        Err(e) if e.kind() == ErrorKind::NotFound && !create => Ok(None),
        Err(e) => Err(icon_err(dir, "locked", &e)),
    }
}

pub(super) fn icon_err(path: &Path, action: &str, error: &io::Error) -> String {
    format!(
        "icons: {} could not be {action}: {}",
        shown_path(path),
        io_message(error)
    )
}
