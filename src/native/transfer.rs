//! Copy and move. One pool copies every selected item, so a thousand small files are as parallel as one
//! big folder; a move deletes only the sources whose copy is whole.
use super::jobs::{Job, JobState, Jobs};
use super::platform::{path_key, Os, Platform};
use super::tree::{self, Meter, Plan};
use super::undo::Step;
use super::wire::{quoted, Out};
use crate::json::escape;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Collide {
    Overwrite,
    Skip,
    Keep,
}

impl Collide {
    pub fn parse(text: &str) -> Self {
        match text {
            "skip" => Self::Skip,
            "keep" => Self::Keep,
            _ => Self::Overwrite,
        }
    }
}

pub struct Transfer {
    pub id: u64,
    pub moving: bool,
    pub collide: Collide,
    pub sources: Vec<PathBuf>,
    pub dest: PathBuf,
}

struct Item {
    src: PathBuf,
    dst: PathBuf,
    /// Nothing was there before, so undo may take all of `dst` away.
    fresh: bool,
    renamed: bool,
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// `name (1).ext`, `name (2).ext` and on, skipping what exists or this run already claimed.
pub fn unique(
    dir: &Path,
    name: &Path,
    claimed: &HashSet<String>,
    style: impl Fn(&str, usize) -> String,
) -> Option<PathBuf> {
    let free = |path: &PathBuf| !exists(path) && !claimed.contains(&path_key(path));
    let stem = name.file_stem()?.to_string_lossy().into_owned();
    let ext = name
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (1..=9999)
        .map(|n| dir.join(format!("{}{ext}", style(&stem, n))))
        .find(free)
}

impl Transfer {
    pub fn announce(&self, jobs: &Jobs, out: &Out) {
        out.line(format!(
            r#"{{"t":"transferstarted","id":{},"n":{},"moving":{}}}"#,
            self.id,
            self.sources.len(),
            self.moving
        ));
        jobs.add(Job {
            id: self.id,
            moving: self.moving,
            file: leaf(self.sources.first().map_or(Path::new(""), |p| p)),
            target: leaf(&self.dest),
            done: 0,
            total: self.sources.len(),
            total_bytes: 0,
            state: JobState::Waiting,
            reason: String::new(),
            undo: false,
            cancelled: false,
            meter: Arc::new(Meter::default()),
            started: None,
        });
    }

    /// Answers the undo steps for what landed.
    pub fn run(self, jobs: &Jobs, out: &Out) -> Vec<Step> {
        let total = self.sources.len();
        let mut meter = Arc::new(Meter::default());
        jobs.update(out, self.id, |job| {
            job.state = JobState::Running;
            job.started = Some(Instant::now());
            meter = Arc::clone(&job.meter);
        });
        let (mut done, mut skipped, mut reason) = (0usize, 0usize, String::new());
        let mut plan = Plan::default();
        let mut items: Vec<Item> = Vec::new();
        let mut unplaced: Vec<PathBuf> = Vec::new();
        let mut claimed = HashSet::new();
        for src in self.sources {
            if meter.cancelled() {
                skipped += 1;
                continue;
            }
            let Some(name) = src.file_name().map(PathBuf::from) else {
                unplaced.push(src);
                continue;
            };
            let mut dst = self.dest.join(&name);
            let mut fresh = !exists(&dst) && !claimed.contains(&path_key(&dst));
            if !fresh {
                match self.collide {
                    Collide::Skip => {
                        skipped += 1;
                        continue;
                    }
                    Collide::Keep => match unique(&self.dest, &name, &claimed, |stem, n| {
                        format!("{stem} ({n})")
                    }) {
                        Some(free) => (dst, fresh) = (free, true),
                        None => {
                            unplaced.push(src);
                            continue;
                        }
                    },
                    Collide::Overwrite => {}
                }
            }
            claimed.insert(path_key(&dst));
            let mut renamed = false;
            if self.moving {
                match std::fs::rename(&src, &dst) {
                    Ok(()) => renamed = true,
                    Err(error) if !tree::needs_copy(&error, &src, &dst) => {
                        reason = format!("{}: {error}", src.display());
                        unplaced.push(src);
                        continue;
                    }
                    Err(_) => {}
                }
            }
            if !renamed {
                plan.add(items.len(), &src, &dst, &meter);
            }
            done += usize::from(renamed);
            items.push(Item {
                src,
                dst,
                fresh,
                renamed,
            });
        }

        let bytes = plan.bytes;
        jobs.update(out, self.id, |job| {
            (job.total_bytes, job.done) = (bytes, done)
        });
        let (whole, failures) = plan.run(items.len(), &meter, &|file| {
            jobs.progress(
                out,
                self.id,
                &file.file_name().unwrap_or_default().to_string_lossy(),
            );
        });
        if let Some(first) = failures.first() {
            reason = format!("{}: {}", first.path.display(), first.error);
        }

        // Only a source whose every file landed may go.
        let copied: Vec<bool> = items
            .iter()
            .zip(&whole)
            .map(|(item, &whole)| !item.renamed && whole)
            .collect();
        let mut kept = vec![false; items.len()];
        if self.moving {
            let at: Vec<usize> = (0..items.len()).filter(|&at| copied[at]).collect();
            let doomed: Vec<PathBuf> = at.iter().map(|&at| items[at].src.clone()).collect();
            for failure in tree::delete(&doomed) {
                kept[at[failure.item]] = true;
                reason = format!("{}: {}", failure.path.display(), failure.error);
            }
        }

        let cancelled = meter.cancelled();
        let mut steps = Vec::new();
        let mut retry: Vec<PathBuf> = unplaced;
        for (at, item) in items.into_iter().enumerate() {
            let landed = item.renamed || (copied[at] && !kept[at]);
            done += usize::from(landed && !item.renamed);
            if landed && self.moving && item.fresh {
                steps.push(Step::Moved {
                    from: item.src,
                    to: item.dst,
                });
            } else {
                // What a failed or cancelled item left behind is still ours to take back.
                if item.fresh && exists(&item.dst) {
                    steps.push(Step::Created { path: item.dst });
                }
                if !landed {
                    retry.push(item.src);
                }
            }
        }
        let failed = retry.len();
        let undo = !steps.is_empty();
        jobs.update(out, self.id, |job| {
            job.state = if failed > 0 && !cancelled {
                JobState::Failed
            } else {
                JobState::Done
            };
            (job.done, job.reason, job.undo, job.cancelled) = (done, reason, undo, cancelled);
        });
        out.line(format!(
            r#"{{"t":"transferdone","id":{},"ok":{done},"failed":{failed},"skipped":{skipped},"cancelled":{cancelled},"retryPaths":[{}],"durable":false,"note":""}}"#,
            self.id,
            quoted(retry.iter().map(|path| Os::to_wire(path))),
        ));
        debug_assert!(done + failed + skipped == total);
        steps
    }
}

fn leaf(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    }
}

/// The names in `sources` that `dest` already holds, as the collision card asks for them.
pub fn collisions(id: u64, sources: &[PathBuf], dest: Option<&Path>) -> String {
    let (mut names, mut total, mut mergeable) = (Vec::new(), 0usize, false);
    for src in sources {
        let Some((dest, name)) = dest.zip(src.file_name()) else {
            continue;
        };
        let dst = dest.join(name);
        if path_key(&dst) == path_key(src) || !exists(&dst) {
            continue;
        }
        total += 1;
        let dir = src.is_dir();
        mergeable |= dir && dst.is_dir();
        if names.len() < 12 {
            let name = name.to_string_lossy();
            let icon = super::kinds::Kind::of(&name, dir).icon();
            names.push(format!(
                r#"{{"n":"{}","d":{dir},"i":"{icon}"}}"#,
                escape(&name)
            ));
        }
    }
    format!(
        r#"{{"t":"collisions","id":{id},"total":{total},"names":[{}],"mergeable":{mergeable}}}"#,
        names.join(",")
    )
}
