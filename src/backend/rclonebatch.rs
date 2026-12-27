// Group list-safe regular files by source folder so one rclone copy and check serve the folder.
use super::super::jobwork::failures;
use super::super::menu_actions::Selected;
use super::super::rclonelog::Log;
use super::super::rcloneproc;
use super::super::undo::ItemIdentity;
use super::{arguments, Progress, Send};
use flea::bytename::ExactText as _;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use unicode_normalization::UnicodeNormalization as _;

#[path = "rclonebatch_resolve.rs"]
mod resolve;

pub(super) use resolve::{resolve_check, resolve_copy};

pub(super) struct BatchItem {
    pub path: String,
    pub name: String,
    pub selected: Vec<Selected>,
    pub size: u64,
}

pub(super) enum Unit {
    Single {
        path: String,
        selected: Vec<Selected>,
    },
    Batch {
        dir: String,
        items: Vec<BatchItem>,
    },
}

pub(super) struct Context<'a, 'p> {
    pub send: &'a Send,
    pub destination: &'a str,
    pub refused: &'a [&'static str],
    pub cancel: &'a AtomicBool,
    pub progress: &'a mut Progress<'p>,
    pub failed: &'a mut Vec<(PathBuf, ItemIdentity)>,
    pub errors: &'a mut Vec<String>,
}

// rclone's Standard/local encoders quote or decode these runes, so --files-from-raw would miss them.
fn rclone_respells(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{201B}' | '\u{2400}'..='\u{241F}' | '\u{2421}' | '\u{FF0E}' | '\u{FF0F}'
        )
}

// rclone --files-from-raw matches Standard NFC names, so unsafe or non-NFC names use copyto.
pub(super) fn list_safe_name(name: &OsStr) -> Option<&str> {
    let text = name.to_str()?;
    if text.is_empty()
        || text == "."
        || text == ".."
        || text.chars().any(rclone_respells)
        || !unicode_normalization::is_nfc(text)
    {
        return None;
    }
    Some(text)
}

fn collision_key(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase().nfc().collect()
}

fn custom_local_encoding() -> bool {
    ["RCLONE_LOCAL_ENCODING", "RCLONE_CONFIG_LOCAL_ENCODING"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
}

pub(super) fn plan(paths: &[String], items: &[Selected]) -> Vec<Unit> {
    let custom_encoding = custom_local_encoding();
    let mut by_path: HashMap<&Path, Vec<Selected>> = HashMap::with_capacity(items.len());
    for item in items {
        by_path
            .entry(item.path.as_path())
            .or_default()
            .push(item.clone());
    }
    let mut name_counts: HashMap<(String, String), usize> = HashMap::new();
    for path in paths {
        let source = flea::bytename::view(path);
        if let (Some(parent), Some(name)) = (
            source.parent(),
            source.file_name().and_then(OsStr::to_str),
        ) {
            let dir = parent.exact_text().into_owned();
            *name_counts.entry((dir, collision_key(name))).or_insert(0) += 1;
        }
    }
    let mut units: Vec<Unit> = Vec::new();
    let mut by_dir: HashMap<String, usize> = HashMap::new();
    for path in paths {
        let source = flea::bytename::view(path);
        let selected = by_path.get(source.as_ref()).cloned().unwrap_or_default();
        let meta = selected.first().and_then(|s| s.current().ok());
        let batchable = (!custom_encoding && meta.as_ref().is_some_and(|m| m.is_file()))
            .then(|| {
                let parent = source.parent()?.exact_text().into_owned();
                let name = list_safe_name(source.file_name()?)?.to_string();
                let collides = name_counts
                    .get(&(parent.clone(), collision_key(&name)))
                    .copied()
                    .unwrap_or(0)
                    > 1;
                (!collides).then(|| (parent, name, meta.as_ref().map_or(0, |m| m.len())))
            })
            .flatten();
        if let Some((dir, name, size)) = batchable {
            let item = BatchItem {
                path: path.clone(),
                name,
                selected,
                size,
            };
            if let Some(&index) = by_dir.get(&dir) {
                if let Unit::Batch { items, .. } = &mut units[index] {
                    items.push(item);
                }
            } else {
                by_dir.insert(dir.clone(), units.len());
                units.push(Unit::Batch {
                    dir,
                    items: vec![item],
                });
            }
        } else {
            units.push(Unit::Single {
                path: path.clone(),
                selected,
            });
        }
    }
    for unit in &mut units {
        if let Unit::Batch { items, .. } = unit
            && items.len() == 1
            && let Some(item) = items.pop()
        {
            *unit = Unit::Single {
                path: item.path,
                selected: item.selected,
            };
        }
    }
    units
}

pub(super) fn copy(ctx: &mut Context<'_, '_>, dir: String, items: Vec<BatchItem>) -> Option<Unit> {
    let ready = resolve::validate_batch(items, ctx.failed, ctx.errors);
    if ready.is_empty() {
        return None;
    }
    let count = ready.len();
    let first_name = ready[0].name.clone();
    let last_name = ready[count - 1].name.clone();
    let base_done = ctx.progress.done;
    let base_bytes = ctx.progress.bytes;
    let batch_bytes: u64 = ready.iter().map(|i| i.size).sum();
    let remaining = ctx
        .progress
        .total_bytes
        .saturating_sub(base_bytes)
        .saturating_sub(batch_bytes);
    let input = list_input(&ready);
    let args = batch_arguments(
        "copy",
        &dir,
        ctx.destination,
        false,
        ctx.send.selection.is_some(),
        ctx.refused,
    );
    let mut log = Log::per_file();
    ctx.progress.sample(&first_name, 0, base_bytes);
    let result = rcloneproc::run_with_input(&args, Some(&input), ctx.cancel, None, false, |line| {
        let prev = log.done_in_batch(count);
        let has_stats = log.line(line);
        let cur = log.done_in_batch(count);
        if has_stats || cur > prev {
            let file = if log.file.is_empty() {
                first_name.as_str()
            } else {
                &log.file
            };
            ctx.progress.done = base_done + cur;
            ctx.progress.total_bytes = ctx.progress.total_bytes.max(
                base_bytes
                    .saturating_add(log.total)
                    .saturating_add(remaining),
            );
            ctx.progress.status("sending", "none", "", log.rate, log.left);
            ctx.progress
                .sample(file, log.size, base_bytes.saturating_add(log.bytes));
        }
    });
    ctx.progress.bytes = base_bytes.saturating_add(log.bytes);
    ctx.progress.total_bytes = ctx.progress.total_bytes.max(ctx.progress.bytes);
    let out = match result {
        Ok(output) => {
            let copied = resolve_copy(
                output.success,
                &log,
                ready,
                &ctx.send.remote,
                ctx.failed,
                ctx.errors,
            );
            ctx.progress.done = base_done + copied.len();
            if copied.is_empty() {
                None
            } else {
                Some(Unit::Batch { dir, items: copied })
            }
        }
        Err(error) => {
            ctx.progress.done = base_done + log.done_in_batch(count);
            if !ctx.cancel.load(Ordering::Relaxed) {
                for item in ready {
                    ctx.failed.extend(failures(&item.selected));
                }
                ctx.errors.push(error);
            }
            None
        }
    };
    ctx.progress.sample(&last_name, 0, ctx.progress.bytes);
    out
}

pub(super) fn check(
    ctx: &mut Context<'_, '_>,
    dir: &str,
    items: Vec<BatchItem>,
    hashes: bool,
    check: &mut &'static str,
) {
    let ready = resolve::validate_batch(items, ctx.failed, ctx.errors);
    if ready.is_empty() {
        return;
    }
    let detail = if *check == "size" {
        "comparing sizes"
    } else {
        "comparing checksums"
    };
    ctx.progress.sample(detail, 0, ctx.progress.bytes);
    ctx.progress.status("checking", check, "", 0, None);
    let input = list_input(&ready);
    let args = batch_arguments("check", dir, ctx.destination, !hashes, false, ctx.refused);
    let mut log = Log::per_file();
    match rcloneproc::run_with_input(&args, Some(&input), ctx.cancel, None, false, |line| {
        log.line(line);
        if log.no_hash {
            *check = "size";
            ctx.progress.sample("comparing sizes", 0, ctx.progress.bytes);
            ctx.progress.status("checking", check, "", 0, None);
        }
    }) {
        Ok(output) => resolve_check(
            output.success,
            &log,
            ready,
            &ctx.send.remote,
            ctx.failed,
            ctx.errors,
        ),
        Err(error) => {
            if !ctx.cancel.load(Ordering::Relaxed) {
                for item in ready {
                    ctx.failed.extend(failures(&item.selected));
                }
                ctx.errors.push(error);
            }
        }
    }
}

pub(super) fn list_input(items: &[BatchItem]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(items.iter().map(|i| i.name.len() + 1).sum());
    for item in items {
        bytes.extend_from_slice(item.name.as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

pub(super) fn batch_arguments(
    op: &str,
    dir: &str,
    target: &str,
    sizes: bool,
    ignore_times: bool,
    refused: &[&str],
) -> Vec<String> {
    let mut args = arguments(op, dir, target, sizes, refused);
    args.retain(|arg| arg != "--create-empty-src-dirs");
    if ignore_times && op == "copy" {
        args.insert(1, "--ignore-times".into());
    }
    if let Some(sep) = args.iter().position(|arg| arg == "--") {
        args.splice(sep..sep, ["--files-from-raw".into(), "-".into()]);
    }
    args
}

#[cfg(test)]
#[path = "rclonebatch_tests.rs"]
mod tests;
