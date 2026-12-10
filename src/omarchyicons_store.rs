// Low-level file safety, undo record persistence, locking and helper invocation for omarchyicons.
use super::{FILE_MAX, FILE_MODE, HELPER, ICON_FILE, LOGO_FILE, MARK, RECORD_MAX, SETS};
use crate::backend::locale::command;
use crate::backend::regfile::open_if_regular_with_meta;
use crate::error::io_message;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub(super) enum WrittenOp {
    Created(PathBuf),
    Updated(PathBuf, Vec<u8>),
}

pub(super) fn check_existing_dir(dir: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_dir() => Ok(true),
        Ok(_) => Err(format!("icons: {} is not a directory", dir.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(icon_err(dir, "inspected", &e)),
    }
}

pub(super) fn ensure_real_dir(dir: &Path, created: &mut Vec<PathBuf>) -> Result<(), String> {
    if check_existing_dir(dir)? {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|e| icon_err(parent, "created", &e))?;
    }
    fs::create_dir(dir).map_err(|e| icon_err(dir, "created", &e))?;
    created.push(dir.to_path_buf());
    Ok(())
}

pub(super) fn prune_empty_dirs(user_root: &Path, sets: &[&str]) {
    for set in sets {
        let _ = fs::remove_dir(user_root.join(set));
    }
    let _ = fs::remove_dir(user_root);
}

pub(super) fn inspect_regular_hash(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Err(format!("icons: {} is not a regular file", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(icon_err(path, "inspected", &e)),
    }
    let (mut file, _) = open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW)
        .map_err(|e| icon_err(path, "read", &e))?;
    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher).map_err(|e| icon_err(path, "read", &e))?;
    Ok(Some(format!("{:x}", hasher.finalize())))
}

pub(super) fn read_bounded_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let (file, meta) = open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW)
        .map_err(|e| icon_err(path, "read", &e))?;
    if meta.len() > FILE_MAX {
        return Err(format!(
            "icons: {} exceeds {} bytes",
            path.display(),
            FILE_MAX
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| icon_err(path, "read", &e))?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(format!(
            "icons: {} exceeds {} bytes",
            path.display(),
            FILE_MAX
        ));
    }
    Ok(bytes)
}

// Sample input: papercraft/com.thisisgm.flea.svg.tpl e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
pub(super) fn read_record(path: &Path) -> Result<Option<BTreeMap<String, String>>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Err(format!("icons: {} is not a regular file", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(icon_err(path, "read", &e)),
    }
    let text =
        crate::userfile::read_text(path, RECORD_MAX).map_err(|e| icon_err(path, "read", &e))?;
    let mut lines = text.split_terminator('\n');
    if lines.next() != Some(MARK) {
        return Err(format!(
            "icons: {} was not written by flea --default",
            path.display()
        ));
    }
    let mut map = BTreeMap::new();
    for line in lines {
        let Some((rel, hash)) = line.split_once(' ') else {
            return Err(format!(
                "icons: {} contains a malformed record line",
                path.display()
            ));
        };
        if split_rel(rel).is_none()
            || !is_sha256_hex(hash)
            || map.insert(rel.to_string(), hash.to_string()).is_some()
        {
            return Err(format!(
                "icons: {} contains an invalid icon record entry",
                path.display()
            ));
        }
    }
    if map.is_empty() {
        return Err(format!(
            "icons: {} contains no recorded templates",
            path.display()
        ));
    }
    Ok(Some(map))
}

pub(super) fn store_record(
    path: &Path,
    entries: &BTreeMap<String, String>,
    exists: bool,
) -> Result<(), String> {
    let mut text = String::from(MARK);
    text.push('\n');
    for (rel, hash) in entries {
        text.push_str(rel);
        text.push(' ');
        text.push_str(hash);
        text.push('\n');
    }
    if exists {
        flea::executable_file::write(path, text.as_bytes(), FILE_MODE)
            .map_err(|e| format!("icons: could not update undo record: {e}"))
    } else {
        flea::executable_file::copy_new(path, &mut text.as_bytes(), text.len() as u64, FILE_MODE)
            .map(|_| ())
            .map_err(|e| format!("icons: could not save undo record: {e}"))
    }
}

pub(super) fn rollback_claim(
    applied: &[WrittenOp],
    created_dirs: &[PathBuf],
    record_path: &Path,
    previous: Option<&BTreeMap<String, String>>,
) -> Result<(), String> {
    let mut errs = Vec::new();
    for op in applied.iter().rev() {
        match op {
            WrittenOp::Created(path) => {
                if let Err(e) = fs::remove_file(path) {
                    if e.kind() != ErrorKind::NotFound {
                        errs.push(icon_err(path, "removed", &e));
                    }
                }
            }
            WrittenOp::Updated(path, old_bytes) => {
                if let Err(e) = flea::executable_file::write(path, old_bytes, FILE_MODE) {
                    errs.push(format!("could not restore {}: {e}", path.display()));
                }
            }
        }
    }
    for dir in created_dirs.iter().rev() {
        let _ = fs::remove_dir(dir);
    }
    let rec_restore = match previous {
        Some(prev) => store_record(record_path, prev, fs::symlink_metadata(record_path).is_ok()),
        None => match fs::remove_file(record_path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(icon_err(record_path, "removed", &e)),
        },
    };
    if let Err(e) = rec_restore {
        errs.push(e);
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("; "))
    }
}

pub(super) fn rollback_release(removed: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    let mut errs = Vec::new();
    for (path, bytes) in removed.iter().rev() {
        if let Some(parent) = path.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                errs.push(icon_err(parent, "created", &e));
                continue;
            }
        }
        if let Err(e) =
            flea::executable_file::copy_new(path, &mut &bytes[..], bytes.len() as u64, FILE_MODE)
        {
            errs.push(format!("could not restore {}: {e}", path.display()));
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

pub(super) fn run_helper(program: &Path, omarchy_root: &Path) -> Result<Option<()>, String> {
    let output = command(program)
        .env("OMARCHY_PATH", omarchy_root)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output();
    match output {
        Ok(out) if out.status.success() => Ok(Some(())),
        Ok(out) => Err(format!("icons: {HELPER} could not finish ({})", out.status)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("icons: {HELPER} could not run: {}", io_message(&e))),
    }
}

pub(super) fn lock_state(dir: &Path) -> Result<File, String> {
    let file = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)
        .map_err(|e| icon_err(dir, "locked", &e))?;
    file.lock().map_err(|e| icon_err(dir, "locked", &e))?;
    Ok(file)
}

pub(super) fn lock_state_if_present(dir: &Path) -> Result<Option<File>, String> {
    match File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)
    {
        Ok(file) => {
            file.lock().map_err(|e| icon_err(dir, "locked", &e))?;
            Ok(Some(file))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(icon_err(dir, "locked", &e)),
    }
}

pub(super) fn icon_err(path: &Path, action: &str, error: &io::Error) -> String {
    format!(
        "icons: {} could not be {action}: {}",
        path.display(),
        io_message(error)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::process::Command;

    #[test]
    fn helper_receives_omarchy_path() {
        const EXPECTED: &str = "FLEA_TEST_HELPER_OMARCHY_PATH";
        if std::env::var_os(EXPECTED).is_some() {
            let dir = TestDir::new("omarchy-helper-env");
            let helper = dir.script(
                HELPER,
                "#!/bin/sh\nset -eu\n[ \"$OMARCHY_PATH\" = \"$FLEA_TEST_HELPER_OMARCHY_PATH\" ]\n",
            );
            assert_eq!(
                run_helper(&helper, &super::super::omarchy_root()).unwrap(),
                Some(())
            );
            return;
        }

        for configured in [None, Some(""), Some("/custom/omarchy")] {
            let mut child = Command::new(std::env::current_exe().unwrap());
            child.args([
                "--exact",
                "defaults::omarchyicons::store::tests::helper_receives_omarchy_path",
            ]);
            if let Some(path) = configured {
                child.env("OMARCHY_PATH", path);
            } else {
                child.env_remove("OMARCHY_PATH");
            }
            child.env(
                EXPECTED,
                configured
                    .filter(|p| !p.is_empty())
                    .unwrap_or("/usr/share/omarchy"),
            );
            let output = child.output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("test result: ok. 1 passed;"),
                "{configured:?}: {stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
