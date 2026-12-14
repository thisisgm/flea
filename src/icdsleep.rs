// A GPU in runtime suspend that lights no display is asleep, and loading its Vulkan driver would wake it.
use crate::vulkan::is_card;
use std::path::{Path, PathBuf};

// The device behind every connected connector, or None when one cannot be resolved, so no GPU counts as asleep.
// Sample input: /sys/class/drm/card0-eDP-1/status "connected" with card0/device linking to /sys/devices/pci0000:00/0000:00:08.1/0000:c4:00.0.
pub(crate) fn lit_devices(drm: &Path) -> Option<Vec<PathBuf>> {
    let mut lit = Vec::new();
    for entry in std::fs::read_dir(drm).ok()? {
        let name = entry.ok()?.file_name();
        let name = name.to_string_lossy();
        let Some((card, _)) = name.split_once('-') else {
            continue;
        };
        if !is_card(card) {
            continue;
        }
        let status = std::fs::read_to_string(drm.join(&*name).join("status")).unwrap_or_default();
        if status.trim() != "connected" {
            continue;
        }
        lit.push(std::fs::canonicalize(drm.join(card).join("device")).ok()?);
    }
    Some(lit)
}

// Only "suspended" is asleep: a missing or unreadable power/runtime_status, or "active", "resuming" and "suspending", is awake.
// Sample input: /sys/bus/pci/devices/0000:01:00.0 whose power/runtime_status reads "suspended" and that no lit connector resolves to.
pub(crate) fn asleep(device: &Path, lit: &[PathBuf]) -> bool {
    let status = std::fs::read_to_string(device.join("power/runtime_status")).unwrap_or_default();
    status.trim() == "suspended"
        && std::fs::canonicalize(device).is_ok_and(|path| !lit.contains(&path))
}
