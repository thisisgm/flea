// A Vulkan driver for a GPU vendor this box does not hold is disabled for the GUI.
use crate::vulkan::{is_hasvk_intel, parse_hex_id, PCI_VENDOR_NVIDIA};
#[cfg(test)]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

// The manifest inventory lives in its own file, read here and by the probe cache's key.
#[path = "icdmanifests.rs"]
pub(crate) mod manifests;
use manifests::{manifests_in, Manifest, VENDOR_SOFTWARE};
// The one walk of the DRM cards that every rule below reads.
#[path = "icdcards.rs"]
mod cards;
use cards::Cards;
// Whether no NVIDIA card drives a display while another card does, so an NVIDIA driver would only wake its GPU.
#[path = "icdidle.rs"]
mod idle;
// Whether a GPU sleeps in runtime suspend and lights no display, so its driver would only wake it.
#[path = "icdsleep.rs"]
mod sleep;
// Whether Mesa's own driver surely draws on a GPU here, so Lavapipe would only map LLVM into every window.
#[path = "icdsoftware.rs"]
mod software;

// The answer of an earlier launch, reused while nothing it was decided from has changed.
#[path = "icdcache.rs"]
mod cache;

use flea::vulkan_env::{owned, DISABLE, MARKER};
// Each of these is the operator choosing drivers, which a launch never second-guesses.
const OPERATOR_CHOICES: [&str; 5] = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES", "VK_ADD_DRIVER_FILES", "VK_LOADER_DRIVERS_SELECT", DISABLE];
// A loader settings file can add drivers or choose them outright, so its presence is an operator choice too.
pub(crate) const SETTINGS_FILE: &str = "vulkan/loader_settings.d/vk_loader_settings.json";
// PCI base class 0x03 is a display controller: VGA, 3D and other display all carry it.
pub(crate) const PCI_CLASS_DISPLAY: u32 = 0x03;
// A PCI class code carries its base class in bits 16 to 23.
pub(crate) const PCI_CLASS_SHIFT: u32 = 16;
// The loader reads only the first 16 entries of its filter (MAX_ADDITIONAL_FILTERS) and drops the rest silently.
const LOADER_FILTERS: usize = 16;

/// Apply exclusions to the child command and return its effective filter, whether the idle or asleep NVIDIA rule applied,
/// and whether the Gen7/Gen8 hasvk-only rule disabled hasvk so GPUI prefers OpenGL while keeping Lavapipe fallback.
pub fn exclude_absent_vendors(
    cmd: &mut Command,
    var: impl Fn(&str) -> Option<OsString>,
) -> (Option<OsString>, bool, bool) {
    let roots = xdg_roots(&var);
    let places = cache::Places {
        boot: Path::new("/proc/sys/kernel/random/boot_id"),
        program: Path::new("/proc/self/exe"),
        pci: Path::new("/sys/bus/pci/devices"),
        drm: Path::new("/sys/class/drm"),
        roots: &roots,
    };
    let (filter, idle, hasvk_disabled) = cache::decide(&var, &places, cache::path(&var));
    let current = var(DISABLE);
    let marker = var(MARKER);
    let stale = owned(current.as_deref(), marker.as_deref());
    // A filter its marker names is a parent Flea's, so it goes with its marker before this launch writes its own.
    if stale {
        cmd.env_remove(DISABLE);
    }
    if marker.is_some() {
        cmd.env_remove(MARKER);
    }
    if let Some(filter) = filter {
        cmd.env(DISABLE, &filter);
        cmd.env(MARKER, &filter);
        return (Some(OsString::from(filter)), idle, hasvk_disabled);
    }
    (if stale { None } else { current }, idle, hasvk_disabled)
}

// The filter to write, or None, and whether the idle or asleep rule added NVIDIA to it: a stale marker is re-decided, an operator choice or settings file wins.
#[cfg(test)]
pub(crate) fn decide_exclusion(
    var: impl Fn(&str) -> Option<OsString>,
    pci: &Path,
    drm: &Path,
    roots: &[PathBuf],
) -> (Option<String>, bool) {
    let (filter, idle, _) = decide_exclusion_detail(var, pci, drm, roots);
    (filter, idle)
}

// Same decision plus whether a Gen7/Gen8 hasvk-only box disabled hasvk manifests, computed in one sysfs walk.
pub(crate) fn decide_exclusion_detail(
    var: impl Fn(&str) -> Option<OsString>,
    pci: &Path,
    drm: &Path,
    roots: &[PathBuf],
) -> (Option<String>, bool, bool) {
    let stale = owned(var(DISABLE).as_deref(), var(MARKER).as_deref());
    if operator_chose_drivers(|name| if stale && name == DISABLE { None } else { var(name) }) {
        return (None, false, false);
    }
    if roots.iter().any(|root| root.join(SETTINGS_FILE).exists()) {
        return (None, false, false);
    }
    let dirs: Vec<PathBuf> = roots.iter().map(|root| root.join("vulkan/icd.d")).collect();
    let drop_hasvk_only = !operator_chose_backend(&var);
    let cards = cards::read(drm);
    let (names, idle, hasvk_disabled) = unused_manifests_detail(
        (pci, drm, cards.as_ref()),
        &dirs,
        idle::nvidia_idle(&var, drm, cards.as_ref()),
        !idle::keeps_dgpu(&var),
        drop_hasvk_only,
    );
    ((!names.is_empty()).then(|| names.join(",")), idle, hasvk_disabled)
}

// A nonempty FLEA_GPUI_BACKEND is the operator's renderer choice, so the hasvk-only OpenGL preference stands down.
fn operator_chose_backend(var: &impl Fn(&str) -> Option<OsString>) -> bool {
    var("FLEA_GPUI_BACKEND")
        .is_some_and(|value| value.to_str().is_none_or(|text| !text.trim().is_empty()))
}


// Empty is absent, the rule QSG_RHI_BACKEND and the pin's loader variables already follow.
fn operator_chose_drivers(var: impl Fn(&str) -> Option<OsString>) -> bool {
    OPERATOR_CHOICES.iter().any(|name| var(name).is_some_and(|value| !value.is_empty()))
}

// Sample input: XDG_DATA_DIRS="/usr/share:/usr/local/share" gives one root per entry, empties dropped.
// Every root the loader searches, in raw OsStrings so one non-UTF-8 path loses nothing.
pub(crate) fn xdg_roots(var: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let set = |name: &str| var(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let list = |name: &str| var(name).map(|value| std::env::split_paths(&value).filter(|dir| !dir.as_os_str().is_empty()).collect::<Vec<_>>()).unwrap_or_default();
    let home = set("HOME");
    let mut roots: Vec<PathBuf> = Vec::new();
    roots.extend(set("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config"))));
    roots.extend(list("XDG_CONFIG_DIRS"));
    roots.extend(["/etc/xdg", "/etc"].map(PathBuf::from));
    roots.extend(set("XDG_DATA_HOME").or_else(|| home.as_ref().map(|h| h.join(".local/share"))));
    roots.extend(list("XDG_DATA_DIRS"));
    roots.extend(
        [
            "/usr/local/share",
            "/usr/share",
            "/run/opengl-driver/share",
            "/run/opengl-driver-32/share",
        ]
        .map(PathBuf::from),
    );
    let mut unique: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !unique.contains(&root) {
            unique.push(root);
        }
    }
    unique
}

// The absent-vendor, asleep and hasvk-only rules, so a test can drive them against a fake sysfs and fake manifest directories.
#[cfg(test)]
fn absent_vendor_manifests(pci: &Path, drm: &Path, dirs: &[PathBuf]) -> Vec<String> {
    unused_manifests_detail((pci, drm, cards::read(drm).as_ref()), dirs, false, true, true).0
}

#[cfg(test)]
fn unused_manifests(
    pci: &Path,
    drm: &Path,
    dirs: &[PathBuf],
    nvidia_idle: bool,
    sleep_rule: bool,
) -> (Vec<String>, bool) {
    let (names, idle, _) = unused_manifests_detail((pci, drm, cards::read(drm).as_ref()), dirs, nvidia_idle, sleep_rule, true);
    (names, idle)
}

// The absent vendors' manifests, then those of a GPU that is asleep, an idle NVIDIA one, or a lone Gen7/Gen8 hasvk GPU.
fn unused_manifests_detail(
    (pci, drm, cards): (&Path, &Path, Option<&Cards>),
    dirs: &[PathBuf],
    nvidia_idle: bool,
    sleep_rule: bool,
    drop_hasvk_only: bool,
) -> (Vec<String>, bool, bool) {
    let Some(gpus) = cards.and_then(|cards| present_devices(pci, drm, cards)) else {
        return (Vec::new(), false, false);
    };
    let Some(manifests) = manifests_in(dirs) else {
        return (Vec::new(), false, false);
    };
    let is_nvidia = |gpu: &(u32, u32)| gpu.0 == PCI_VENDOR_NVIDIA;
    let mut present: Vec<(u32, u32)> = gpus.iter().map(|gpu| gpu.id).collect();
    let all_hasvk = present.iter().all(|gpu| is_hasvk_intel(*gpu));
    let drop_hasvk = drop_hasvk_only && all_hasvk;
    let nvidia_here = present.iter().any(is_nvidia);
    let awake: Vec<(u32, u32)> = gpus
        .iter()
        .filter(|gpu| !gpu.asleep)
        .map(|gpu| gpu.id)
        .collect();
    // An asleep GPU loses its drivers only beside an awake GPU that a hardware driver here drives, so the only GPU is never dropped.
    if sleep_rule && awake.len() < present.len() && driven(&manifests, &awake) {
        present = awake;
    }
    let others: Vec<(u32, u32)> = present
        .iter()
        .filter(|gpu| !is_nvidia(gpu))
        .copied()
        .collect();
    if nvidia_idle && present.iter().any(is_nvidia) && driven(&manifests, &others) {
        present = others;
    }
    if !software::unneeded(&gpus, &manifests) {
        present.push((VENDOR_SOFTWARE, 0));
    }
    let names = excluded(&manifests, &present, !drop_hasvk);
    let hasvk_disabled = drop_hasvk
        && names.iter().any(|name| {
            manifests
                .iter()
                .any(|entry| entry.2 && entry.0.eq_ignore_ascii_case(name))
        });
    (
        names,
        nvidia_here && !present.iter().any(is_nvidia),
        hasvk_disabled,
    )
}

// One of these GPUs has a hardware driver of its own, so disabling the rest never leaves GPUI only Lavapipe.
fn driven(manifests: &[Manifest], gpus: &[(u32, u32)]) -> bool {
    let drives = |gpu: (u32, u32), entry: &Manifest| {
        if is_hasvk_intel(gpu) {
            entry.2
        } else {
            entry.1 == Some(gpu.0)
        }
    };
    gpus.iter()
        .any(|gpu| manifests.iter().any(|entry| drives(*gpu, entry)))
}

// One (vendor, device) pair and everything the rules ask about it, read once.
struct Gpu {
    id: (u32, u32),
    // Only when every device naming the pair is, read through the PCI device and each DRM card alike.
    asleep: bool,
    // The kernel driver of each device naming the pair.
    drivers: Vec<OsString>,
}

impl Gpu {
    // A GPU handed to a virtual machine keeps its PCI ids here, but vfio-pci holds it and nothing on this host can draw on it.
    fn bound_to(&self, drivers: &[&str]) -> bool {
        self.drivers.iter().any(|held| drivers.iter().any(|driver| held == driver))
    }
}

// Every display device, or None when the box holds a GPU this cannot name, so nothing is excluded.
// Sample input: /sys/bus/pci/devices/0000:03:00.0 with class 0x030000, vendor 0x1002 and device 0x744c, and drm card1 on that device.
fn present_devices(pci: &Path, drm: &Path, cards: &Cards) -> Option<Vec<Gpu>> {
    let lit = sleep::lit_devices(drm, cards);
    let id = |device: &Path, name: &str| parse_hex_id(&std::fs::read_to_string(device.join(name)).ok()?);
    let mut gpus: Vec<Gpu> = Vec::new();
    // An unreadable device id names no class, so it decides nothing, exactly as an unreadable vendor does.
    let mut add = |device: &Path| {
        let pair = (id(device, "vendor")?, id(device, "device")?);
        let asleep = lit.as_deref().is_some_and(|lit| sleep::asleep(device, lit));
        let driver = std::fs::read_link(device.join("driver")).ok();
        let driver = driver.and_then(|link| Some(link.file_name()?.to_os_string()));
        match gpus.iter_mut().find(|held| held.id == pair) {
            Some(held) => {
                held.asleep &= asleep;
                held.drivers.extend(driver);
            }
            None => gpus.push(Gpu { id: pair, asleep, drivers: driver.into_iter().collect() }),
        }
        Some(())
    };
    for entry in std::fs::read_dir(pci).ok()? {
        let device = entry.ok()?.path();
        if id(&device, "class")? >> PCI_CLASS_SHIFT == PCI_CLASS_DISPLAY {
            add(&device)?;
        }
    }
    for node in &cards.nodes {
        let device = drm.join(node).join("device");
        // A card off the PCI bus, a SoC GPU, a virtio-mmio GPU or an evdi dock, has no PCI vendor, and any ICD might drive it.
        if std::fs::read_link(device.join("subsystem")).ok()?.file_name()? != "pci" {
            return None;
        }
        add(&device)?;
    }
    (!gpus.is_empty()).then_some(gpus)
}

// Disabled only when every case-insensitive namesake names an absent vendor or a hasvk driver this launch does not keep, NVIDIA's names first.
fn excluded(manifests: &[Manifest], present: &[(u32, u32)], keep_hasvk: bool) -> Vec<String> {
    let absent = |vendor: &Option<u32>| vendor.is_some_and(|id| !present.iter().any(|(held, _)| *held == id));
    let hasvk_class_here = keep_hasvk && present.iter().any(|id| is_hasvk_intel(*id));
    let useless = |entry: &Manifest| absent(&entry.1) || (entry.2 && !hasvk_class_here);
    let mut names: Vec<(bool, String)> = manifests
        .iter()
        .filter(|(name, _, _)| literal_glob(name))
        .filter(|(name, _, _)| {
            manifests
                .iter()
                .filter(|(other, _, _)| other.eq_ignore_ascii_case(name))
                .all(useless)
        })
        .map(|(name, vendor, _)| (*vendor != Some(PCI_VENDOR_NVIDIA), name.to_ascii_lowercase()))
        .collect();
    // One entry a name, kept NVIDIA's if any namesake is, then NVIDIA's names ahead of the rest.
    names.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    names.dedup_by(|later, earlier| later.1 == earlier.1);
    names.sort();
    names.into_iter().take(LOADER_FILTERS).map(|(_, name)| name).collect()
}

// A comma splits the loader's list and a star or tilde is special in it, so only a name the filter reads literally is written.
fn literal_glob(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

#[cfg(test)]
#[path = "icdexclude_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "icdexclude_manifests_tests.rs"]
mod manifest_tests;

#[cfg(test)]
#[path = "icdsleep_tests.rs"]
mod sleep_tests;

#[cfg(test)]
#[path = "icdsoftware_tests.rs"]
mod software_tests;
