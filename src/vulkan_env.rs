use std::ffi::{OsStr, OsString};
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

// Mesa's device-select layer asks the compositor for its GPU twice, which GPUI has already asked for itself.
pub const DEVICE_SELECT_OFF: &str = "NODEVICE_SELECT";
// The value Flea wrote, so a child gets the layer back and an operator's own setting stays.
pub const DEVICE_SELECT_MARKER: &str = "FLEA_NODEVICE_SELECT";
// Each of these asks the layer for something, so the layer stays on for it.
const DEVICE_SELECT_CHOICES: [&str; 3] = [
    "DRI_PRIME",
    "MESA_VK_DEVICE_SELECT",
    "MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE",
];

/// Turns the layer off for the window, unless the operator set it or asked it for a device.
pub fn skip_device_select(command: &mut Command, var: impl Fn(&str) -> Option<OsString>) {
    let ours = owned(
        var(DEVICE_SELECT_OFF).as_deref(),
        var(DEVICE_SELECT_MARKER).as_deref(),
    );
    let set = !ours && var(DEVICE_SELECT_OFF).is_some();
    if set || DEVICE_SELECT_CHOICES.iter().any(|name| var(name).is_some()) {
        return;
    }
    command.env(DEVICE_SELECT_OFF, "1");
    command.env(DEVICE_SELECT_MARKER, "1");
}

fn drop_device_select(command: &mut Command, var: impl Fn(&str) -> Option<OsString>) {
    let marker = var(DEVICE_SELECT_MARKER);
    if owned(var(DEVICE_SELECT_OFF).as_deref(), marker.as_deref()) {
        command.env_remove(DEVICE_SELECT_OFF);
    }
    if marker.is_some() {
        command.env_remove(DEVICE_SELECT_MARKER);
    }
}

pub fn restore(command: &mut Command) {
    drop_display_pin(command);
    drop_exclusion(command);
    drop_device_select(command, |name| std::env::var_os(name));
}

#[cfg(test)]
mod tests {
    use super::*;

    type Set = [(&'static str, &'static str)];

    fn after(
        set: &Set,
        change: impl Fn(&mut Command, &dyn Fn(&str) -> Option<OsString>),
    ) -> Vec<(String, Option<String>)> {
        let var = |name: &str| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| OsString::from(value))
        };
        let mut command = Command::new("true");
        change(&mut command, &var);
        let text = |value: &OsStr| value.to_string_lossy().into_owned();
        command
            .get_envs()
            .map(|(key, value)| (text(key), value.map(text)))
            .collect()
    }

    #[test]
    fn the_layer_is_off_unless_the_operator_uses_it() {
        let off = [
            (DEVICE_SELECT_MARKER.to_string(), Some("1".to_string())),
            (DEVICE_SELECT_OFF.to_string(), Some("1".to_string())),
        ];
        let inherited = [(DEVICE_SELECT_OFF, "1"), (DEVICE_SELECT_MARKER, "1")];
        for set in [&[] as &Set, &inherited] {
            assert_eq!(
                after(set, |command, var| skip_device_select(command, var)),
                off
            );
        }
        for name in DEVICE_SELECT_CHOICES.into_iter().chain([DEVICE_SELECT_OFF]) {
            let left = after(&[(name, "")], |command, var| {
                skip_device_select(command, var)
            });
            assert!(left.is_empty(), "{name}");
        }
    }

    #[test]
    fn a_child_gets_back_only_what_flea_took() {
        let dropped = |set: &Set| after(set, |command, var| drop_device_select(command, var));
        let marker = (DEVICE_SELECT_MARKER.to_string(), None);
        let ours = [(DEVICE_SELECT_OFF, "1"), (DEVICE_SELECT_MARKER, "1")];
        assert_eq!(
            dropped(&ours),
            [marker.clone(), (DEVICE_SELECT_OFF.to_string(), None)]
        );
        // The operator's own value stays, with or without a marker beside it.
        assert_eq!(
            dropped(&[(DEVICE_SELECT_OFF, "0"), (DEVICE_SELECT_MARKER, "1")]),
            [marker]
        );
        assert!(dropped(&[(DEVICE_SELECT_OFF, "1")]).is_empty());
    }
}
