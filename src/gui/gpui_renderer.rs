use crate::vulkan;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

pub(super) fn configure(cmd: &mut Command) {
    clear_qt_renderer(cmd);
    cmd.env_remove(vulkan::PIN_MARKER);
    let inherited = flea::vulkan_env::pin_is_marked(std::env::var_os(vulkan::PIN_MARKER).as_deref());
    flea::vulkan_env::restore(cmd);
    // Probe the same unrestricted list the child will see, not the parent's stale display pin.
    let var = |name: &str| {
        if inherited && matches!(name, "VK_DRIVER_FILES" | "VK_ICD_FILENAMES" | vulkan::PIN_MARKER) {
            None
        } else {
            std::env::var_os(name)
        }
    };
    let (filter, idle) = crate::icdexclude::exclude_absent_vendors(cmd, var);
    if apply_hasvk_fallback(
        cmd,
        &var,
        Path::new("/sys/bus/pci/devices"),
        Path::new("/sys/class/drm"),
    ) {
        eprintln!(
            "flea: Intel Gen7/Gen8 (hasvk) GPU detected; starting on OpenGL (set FLEA_GPUI_BACKEND=vulkan to override)"
        );
    }
    // GPUI reads compositor dmabuf/DRI3 feedback and tests adapters against its real surface.
    // A Qt connector pin would hide adapters from that selection and its GL fallback.
    if std::env::var_os("FLEA_GPU_REPORT").as_deref() == Some(OsStr::new("1")) {
        let filter = filter.as_deref().and_then(OsStr::to_str).unwrap_or_default();
        let operator = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"]
            .iter()
            .any(|key| var(key).is_some_and(|value| !value.is_empty()));
        eprintln!(
            "flea-gpu-policy: excluded={filter:?} operator_icd={operator} nvidia_idle_disabled={idle} selection=compositor-feedback"
        );
    }
}

// Issue #160: when every GPU on the box is Gen7/Gen8 Intel (hasvk), prefer OpenGL unless the operator chose a backend.
fn apply_hasvk_fallback(
    cmd: &mut Command,
    var: &impl Fn(&str) -> Option<OsString>,
    pci: &Path,
    drm: &Path,
) -> bool {
    if var("FLEA_GPUI_BACKEND").is_some_and(|value| !value.is_empty()) {
        return false;
    }
    if crate::icdexclude::hasvk_only(pci, drm) {
        cmd.env("FLEA_GPUI_BACKEND", "opengl");
        return true;
    }
    false
}

fn clear_qt_renderer(cmd: &mut Command) {
    for key in [
        "QSG_RHI_BACKEND",
        "FLEA_RENDERER_AUTOMATIC",
        "QT_VK_PHYSICAL_DEVICE_INDEX",
    ] {
        cmd.env_remove(key);
    }
}

#[cfg(test)]
#[path = "gpui_renderer_nvidia_tests.rs"]
mod nvidia_tests;
