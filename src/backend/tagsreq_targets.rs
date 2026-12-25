//! The existing tag transaction uses held menu objects or ordinary listing paths.
use super::*;
use crate::backend::{
    menu_actions::Selected,
    menutags_io::{PinIdentity, Pinned},
    tags,
};
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;

// Hold descriptors only for small selections; larger ones drop each handle after capture and reopen with a full identity proof right before each write or rollback.
pub(super) const HELD_PIN_CAP: usize = 16;

pub(super) struct Target {
    pub(super) path: PathBuf,
    kind: TargetKind,
}

enum TargetKind {
    Path,
    Held { pin: Pinned, meta: Metadata },
    Reopen(ReopenTarget),
}

struct ReopenTarget {
    selected: Selected,
    identity: PinIdentity,
    taggable: bool,
    raw: Result<Option<Vec<u8>>, FleaError>,
}

pub(super) fn capture(
    paths: Vec<PathBuf>,
    selected: Option<Vec<Selected>>,
) -> Result<Vec<Target>, FleaError> {
    let Some(selected) = selected else {
        return Ok(paths
            .into_iter()
            .map(|path| Target { path, kind: TargetKind::Path })
            .collect());
    };
    if paths.len() != selected.len() {
        return Err(FleaError {
            where_: "settags".into(),
            path: String::new(),
            msg: super::super::menu_actions::SELECTION_CHANGED.into(),
        });
    }
    let hold = selected.len() <= HELD_PIN_CAP;
    let mut unsupported_devs = HashSet::new();
    paths
        .into_iter()
        .zip(selected)
        .map(|(path, item)| {
            let failure = |msg| FleaError {
                where_: "settags".into(),
                path: path.to_string_lossy().into_owned(),
                msg,
            };
            if path != item.path {
                return Err(failure(super::super::menu_actions::SELECTION_CHANGED.into()));
            }
            let (pin, meta) = Pinned::open_meta(&item).map_err(failure)?;
            if hold {
                return Ok(Target { path, kind: TargetKind::Held { pin, meta } });
            }
            let taggable = meta.is_file() || meta.is_dir();
            let identity = PinIdentity::record(&meta, taggable.then(|| pin.generation()).flatten());
            let raw = if !taggable || unsupported_devs.contains(&identity.dev()) {
                Ok(None)
            } else {
                match pin.read_raw_checked() {
                    Ok(bytes) => Ok(bytes),
                    Err((error, unsupported)) => {
                        if unsupported {
                            unsupported_devs.insert(identity.dev());
                        }
                        Err(error)
                    }
                }
            };
            drop(pin);
            Ok(Target {
                path,
                kind: TargetKind::Reopen(ReopenTarget { selected: item, identity, taggable, raw }),
            })
        })
        .collect()
}

impl Target {
    fn reopen(&self, reopen: &ReopenTarget) -> Result<Pinned, FleaError> {
        Pinned::reopen(&reopen.selected, &reopen.identity).map_err(|msg| FleaError {
            where_: "settags".into(),
            path: flea::bytename::path_text(&self.path).into_owned(),
            msg,
        })
    }

    fn write(&self, names: &[String]) -> Result<(), FleaError> {
        match &self.kind {
            TargetKind::Path => tags::write_names(&self.path, names),
            TargetKind::Held { pin, .. } => pin.write_names(names),
            TargetKind::Reopen(reopen) => self.reopen(reopen)?.write_names(names),
        }
    }

    fn restore(&self, raw: &Option<Vec<u8>>) -> Result<(), FleaError> {
        match &self.kind {
            TargetKind::Path => tags::restore(&self.path, raw),
            TargetKind::Held { pin, .. } => pin.restore(raw),
            TargetKind::Reopen(reopen) => self.reopen(reopen)?.restore(raw),
        }
    }
}

// Every file or none: probe and read every target before writing, then roll back through the same held or identity-checked objects.
pub(super) fn write(base: &Path, targets: Vec<Target>, op: &str, tag: &str) -> Written {
    let mut skipped = Vec::new();
    let mut targets: Vec<_> = targets
        .into_iter()
        .filter(|target| {
            let taggable = match &target.kind {
                TargetKind::Path => target
                    .path
                    .symlink_metadata()
                    .map_or(true, |meta| meta.is_file() || meta.is_dir()),
                TargetKind::Held { meta, .. } => meta.is_file() || meta.is_dir(),
                TargetKind::Reopen(reopen) => reopen.taggable,
            };
            if !taggable {
                skipped.push(row_name(base, &target.path));
            }
            taggable
        })
        .collect();
    let mut devs = HashSet::new();
    let mut befores = Vec::with_capacity(targets.len());
    for target in &mut targets {
        let missing = |error: FleaError| FleaError {
            where_: "settags".into(),
            path: target.path.to_string_lossy().into_owned(),
            msg: error.msg,
        };
        let (raw, dev, ino, born, generation) = match &mut target.kind {
            TargetKind::Path => {
                let meta = target.path.symlink_metadata().map_err(|error| {
                    crate::error::from_io("settags", &target.path.to_string_lossy(), &error)
                })?;
                if devs.insert(meta.dev())
                    && let Some(refused) = tags::support_error(&target.path)
                {
                    return Err(refused);
                }
                let raw = tags::read_raw(&target.path).map_err(missing)?;
                (
                    raw,
                    meta.dev(),
                    meta.ino(),
                    super::super::permissions::born_of(&meta),
                    super::super::filegen::of_path(&target.path),
                )
            }
            TargetKind::Held { pin, meta } => {
                if devs.insert(meta.dev())
                    && let Some(refused) = tags::support_error(&target.path)
                {
                    return Err(refused);
                }
                let raw = pin.read_raw().map_err(missing)?;
                (raw, meta.dev(), meta.ino(), super::super::permissions::born_of(meta), pin.generation())
            }
            TargetKind::Reopen(reopen) => {
                let dev = reopen.identity.dev();
                if devs.insert(dev)
                    && let Some(refused) = tags::support_error(&target.path)
                {
                    return Err(refused);
                }
                let raw = std::mem::replace(&mut reopen.raw, Ok(None)).map_err(missing)?;
                (raw, dev, reopen.identity.ino(), reopen.identity.born(), reopen.identity.generation())
            }
        };
        befores.push((raw, dev, ino, (born, generation)));
    }
    let carried: Vec<Vec<String>> = befores
        .iter()
        .map(|(raw, ..)| raw.as_ref().map(|raw| tags::parse(raw)).unwrap_or_default())
        .collect();
    let op = resolved(op, tag, &carried);
    let mut steps = Vec::new();
    let mut written = Vec::new();
    for (idx, ((target, (before, dev, ino, (born, generation))), names)) in
        targets.iter().zip(befores).zip(carried).enumerate()
    {
        let after = match tags::apply(&names, op, tag) {
            Ok(after) => after,
            Err(error) => {
                return finish_failure(base, &targets, &written, steps, error);
            }
        };
        if names == after {
            continue;
        }
        if let Err(error) = target.write(&after) {
            return finish_failure(
                base,
                &targets,
                &written,
                steps,
                FleaError {
                    where_: "settags".into(),
                    path: target.path.to_string_lossy().into_owned(),
                    msg: error.msg,
                },
            );
        }
        let after = (!after.is_empty()).then(|| tags::join(&after));
        written.push(idx);
        steps.push(Step::Tags { path: target.path.clone(), before, after, dev, ino, born, generation });
        after_write_hook(idx, &target.path);
    }
    Ok(TagOutcome::Done {
        ok: steps.len(),
        steps,
        op,
        skipped,
    })
}

fn finish_failure(
    base: &Path,
    targets: &[Target],
    written: &[usize],
    steps: Vec<Step>,
    mut error: FleaError,
) -> Written {
    let stuck = rollback(targets, written, steps);
    if stuck.is_empty() {
        return Err(error);
    }
    let item_word = if stuck.len() == 1 { "item" } else { "items" };
    error.msg = format!(
        "{}; rollback failed for {} {} ({}); left tagged and recorded in undo",
        error.msg,
        stuck.len(),
        item_word,
        stuck_summary(base, &stuck),
    );
    Ok(TagOutcome::Partial { error, applied: stuck })
}

fn stuck_summary(base: &Path, stuck: &[Step]) -> String {
    let mut names = Vec::new();
    for step in stuck.iter().take(3) {
        if let Step::Tags { path, .. } = step {
            names.push(row_name(base, path));
        }
    }
    if stuck.len() > names.len() {
        names.push(format!("+{} more", stuck.len() - names.len()));
    }
    names.join(", ")
}

fn rollback(targets: &[Target], written: &[usize], steps: Vec<Step>) -> Vec<Step> {
    let mut stuck = Vec::new();
    for (&idx, step) in written.iter().zip(steps).rev() {
        let failed = match &step {
            Step::Tags { before, .. } => targets[idx].restore(before).is_err(),
            _ => false,
        };
        if failed {
            stuck.push(step);
        }
    }
    stuck.reverse();
    stuck
}

#[cfg(test)]
type AfterWriteHook = fn(usize, &Path);

#[cfg(test)]
thread_local! {
    pub(super) static AFTER_WRITE_HOOK: std::cell::Cell<Option<AfterWriteHook>> =
        const { std::cell::Cell::new(None) };
}

fn after_write_hook(_idx: usize, _path: &Path) {
    #[cfg(test)]
    if let Some(hook) = AFTER_WRITE_HOOK.with(|slot| slot.get()) {
        hook(_idx, _path);
    }
}
