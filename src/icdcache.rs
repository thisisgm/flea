// The driver choice of an earlier launch in this boot, kept while everything it was decided from still reads the same.
use super::{cards, decide_exclusion_detail, literal_glob, manifests, owned, present_devices};
use super::{operator_chose_backend, operator_chose_drivers};
use super::{DISABLE, LOADER_FILTERS, MARKER, SETTINGS_FILE};
use crate::backend::regfile;
use std::ffi::OsString;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const HEADER: &str = "flea-icd-filter 1";
const MAX_CACHE_BYTES: u64 = 256 * 1024;
const MAX_FACT_BYTES: u64 = 64 * 1024;
// A desktop has tens of PCI devices and DRM nodes; past this the scan runs instead.
const MAX_NODES: usize = 1024;

/// Where one launch looks: the kernel's folders, the loader's, and this program.
pub(super) struct Places<'a> {
    pub(super) boot: &'a Path,
    pub(super) program: &'a Path,
    pub(super) pci: &'a Path,
    pub(super) drm: &'a Path,
    pub(super) roots: &'a [PathBuf],
}

type Choice = (Option<String>, bool, bool);

/// `decide_exclusion_detail`, answered from `cache` when nothing it reads has changed. Every doubt runs the scan.
pub(super) fn decide(
    var: impl Fn(&str) -> Option<OsString>,
    places: &Places,
    cache: Option<PathBuf>,
) -> Choice {
    let scan = || decide_exclusion_detail(&var, places.pci, places.drm, places.roots);
    let stale = owned(var(DISABLE).as_deref(), var(MARKER).as_deref());
    if operator_chose_drivers(|name| {
        if stale && name == DISABLE {
            None
        } else {
            var(name)
        }
    }) {
        return scan();
    }
    let facts = cache.and_then(|cache| Some((cache, facts(&var, places)?)));
    let Some((cache, facts)) = facts else {
        return scan();
    };
    if let Some(choice) = recall(&cache, &facts) {
        return choice;
    }
    let choice = scan();
    // With two GPUs the answer also follows which one sleeps and which lights a display, and both change at any time.
    if lone_gpu(places) && !choice.1 {
        keep(&cache, &facts, &choice);
    }
    choice
}

pub(super) fn path(var: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| {
        let dir = var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        dir.filter(|dir| dir.is_absolute())
    };
    let cache = set("XDG_CACHE_HOME").or_else(|| Some(set("HOME")?.join(".cache")))?;
    Some(cache.join("flea/icd-filter"))
}

// sysfs folders are made anew when their inodes leave memory, so their names are compared and not their times.
// None when a fact cannot be read, which is never the same as a fact that reads empty.
fn facts(var: &impl Fn(&str) -> Option<OsString>, places: &Places) -> Option<String> {
    let mut facts = vec![
        regfile::read_text(places.boot, MAX_FACT_BYTES).ok()?,
        stamp(places.program)?,
        format!("backend {}", operator_chose_backend(var)),
        names(places.pci)?,
    ];
    let nodes = names(places.drm)?;
    let cards = cards::read(places.drm)?;
    facts.push(nodes);
    for node in &cards.nodes {
        // Sample text: "DRIVER=i915\nPCI_CLASS=30000\nPCI_ID=8086:A780\n...", which changes with the driver bound to it.
        let device = places.drm.join(node).join("device/uevent");
        facts.push(regfile::read_text(&device, MAX_FACT_BYTES).ok()?);
        // Sleep state and lit connectors decide whether a lone GPU keeps Lavapipe, so include both in the key.
        // Sysfs reports st_size = PAGE_SIZE (4096) even for short values, so use MAX_FACT_BYTES rather than a smaller cap.
        let power = places.drm.join(node).join("device/power/runtime_status");
        let status = regfile::read_text(&power, MAX_FACT_BYTES).unwrap_or_default();
        facts.push(format!("{} {}", cards.lit.contains(node), status.trim()));
    }
    for root in places.roots {
        if root.join(SETTINGS_FILE).exists() {
            return None;
        }
    }
    let dirs: Vec<PathBuf> = places
        .roots
        .iter()
        .map(|root| root.join("vulkan/icd.d"))
        .collect();
    for manifest in manifests::manifest_paths(&dirs)? {
        facts.push(stamp(&manifest)?);
    }
    Some(facts.join("\n"))
}

// Sample output: "\"/usr/share/vulkan/icd.d/intel_icd.json\" 5512 163 1760000000.0 1760000100.5".
fn stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    Some(format!(
        "{path:?} {} {} {}.{} {}.{}",
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec()
    ))
}

fn names(dir: &Path) -> Option<String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        names.push(entry.ok()?.file_name().into_string().ok()?);
        if names.len() > MAX_NODES {
            return None;
        }
    }
    names.sort_unstable();
    Some(names.join(" "))
}

fn lone_gpu(places: &Places) -> bool {
    let cards = cards::read(places.drm);
    let gpus = cards.and_then(|cards| present_devices(places.pci, places.drm, &cards));
    gpus.is_some_and(|gpus| gpus.len() == 1)
}

// Sample file: "flea-icd-filter 1\nfalse intel_hasvk_icd.json\n<facts>".
fn recall(cache: &Path, facts: &str) -> Option<Choice> {
    let text = regfile::read_text(cache, MAX_CACHE_BYTES).ok()?;
    let (header, rest) = text.split_once('\n')?;
    let (choice, kept) = rest.split_once('\n')?;
    if header != HEADER || kept != facts {
        return None;
    }
    let (hasvk, filter) = choice.split_once(' ')?;
    let hasvk = hasvk.parse().ok()?;
    if filter.is_empty() {
        return Some((None, false, hasvk));
    }
    let names: Vec<_> = filter.split(',').collect();
    let valid = names.len() <= LOADER_FILTERS && names.iter().all(|name| literal_glob(name));
    valid.then(|| (Some(filter.to_string()), false, hasvk))
}

// The write "Predictable path writes" describes. A failure costs the next launch its shortcut and nothing else.
fn keep(cache: &Path, facts: &str, (filter, _, hasvk): &Choice) {
    let own = format!("{HEADER}\n");
    let ours = |bytes: &[u8]| bytes.starts_with(own.as_bytes());
    if !crate::persistdoc::replaceable(cache, MAX_CACHE_BYTES, own.as_bytes(), ours) {
        return;
    }
    let Some(dir) = cache.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let filter = filter.as_deref().unwrap_or_default();
    let text = format!("{own}{hasvk} {filter}\n{facts}");
    let temporary = PathBuf::from(format!("{}.{}.tmp", cache.display(), std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()))
        .and_then(|()| std::fs::rename(&temporary, cache));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
}

#[cfg(test)]
#[path = "icdcache_tests.rs"]
mod tests;
