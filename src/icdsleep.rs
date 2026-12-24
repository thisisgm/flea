// A GPU in runtime suspend that lights no display is asleep, and loading its Vulkan driver would wake it.
use super::cards::Cards;
use std::path::{Path, PathBuf};

// The device behind every connected connector, or None when one cannot be resolved, so no GPU counts as asleep.
// Sample input: card0 lit, with card0/device linking to /sys/devices/pci0000:00/0000:00:08.1/0000:c4:00.0.
pub(crate) fn lit_devices(drm: &Path, cards: &Cards) -> Option<Vec<PathBuf>> {
    let device = |card: &String| std::fs::canonicalize(drm.join(card).join("device")).ok();
    cards.lit.iter().map(device).collect()
}

// Only "suspended" is asleep: a missing or unreadable power/runtime_status, or "active", "resuming" and "suspending", is awake.
// Sample input: /sys/bus/pci/devices/0000:01:00.0 whose power/runtime_status reads "suspended" and that no lit connector resolves to.
pub(crate) fn asleep(device: &Path, lit: &[PathBuf]) -> bool {
    let status = std::fs::read_to_string(device.join("power/runtime_status")).unwrap_or_default();
    status.trim() == "suspended"
        && std::fs::canonicalize(device).is_ok_and(|path| !lit.contains(&path))
}
