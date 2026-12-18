use std::ffi::OsStr;
use std::process::Command;

pub const PIN_MARKER: &str = "FLEA_VK_PIN";

// Empty is absent, the same rule QSG_RHI_BACKEND and the loader variables already follow.
pub fn pin_is_marked(marker: Option<&OsStr>) -> bool {
    marker.is_some_and(|value| !value.is_empty())
}

// Undo this launcher's pin for a child, leaving an operator's own VK_DRIVER_FILES untouched.
pub fn drop_display_pin(command: &mut Command) {
    if !pin_is_marked(std::env::var_os(PIN_MARKER).as_deref()) {
        return;
    }
    command.env_remove("VK_DRIVER_FILES");
    command.env_remove("VK_ICD_FILENAMES");
    command.env_remove(PIN_MARKER);
}

// The loader takes comma-separated manifest globs at vkCreateInstance.
pub const DISABLE: &str = "VK_LOADER_DRIVERS_DISABLE";
// The exact filter Flea wrote, used to distinguish later operator overrides.
pub const MARKER: &str = "FLEA_VK_DISABLE";

// Undo this launcher's exclusion for a child, leaving an operator's own filter untouched.
fn drop_exclusion(command: &mut Command) {
    let marker = std::env::var_os(MARKER);
    if owned(std::env::var_os(DISABLE).as_deref(), marker.as_deref()) {
        command.env_remove(DISABLE);
    }
    if marker.is_some() {
        command.env_remove(MARKER);
    }
}

// Sample input: filter "*intel_hasvk*" and marker "*intel_hasvk*" give true.
pub fn owned(filter: Option<&OsStr>, marker: Option<&OsStr>) -> bool {
    marker.is_some_and(|marker| !marker.is_empty() && filter == Some(marker))
}

pub fn restore(command: &mut Command) {
    drop_display_pin(command);
    drop_exclusion(command);
}
