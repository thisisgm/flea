use super::{tests::{config, ECHO}, Runtime};
use crate::backend::testdir::TestDir;

#[test]
fn plugin_children_drop_only_fleas_vulkan_environment() {
    const CASE: &str = "FLEA_TEST_PLUGIN_VULKAN";
    if let Ok(mode) = std::env::var(CASE) {
        let dir = TestDir::new("plugin-vulkan");
        let checks = if mode == "marked" {
            r#"
[ -z "${FLEA_VK_PIN+x}${FLEA_VK_DISABLE+x}" ] &&
[ -z "${VK_DRIVER_FILES+x}${VK_ICD_FILENAMES+x}${VK_LOADER_DRIVERS_DISABLE+x}" ] || exit 1
"#
        } else {
            r#"
[ -z "${FLEA_VK_PIN+x}${FLEA_VK_DISABLE+x}" ] &&
[ "$VK_DRIVER_FILES" = driver.json ] && [ "$VK_ICD_FILENAMES" = legacy.json ] &&
[ "$VK_LOADER_DRIVERS_DISABLE" = user.json ] || exit 1
"#
        };
        let script = format!("#!/bin/sh\n{checks}{}", ECHO.trim_start_matches("#!/bin/sh\n"));
        let runtime = Runtime::new(config(&dir, &script));
        runtime.ensure_ready().unwrap();
        return;
    }

    for mode in ["marked", "operator"] {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "plugin_runtime::vulkan_tests::plugin_children_drop_only_fleas_vulkan_environment",
            ])
            .env(CASE, mode)
            .env_remove("FLEA_VK_PIN")
            .env("FLEA_VK_DISABLE", "flea.json")
            .env("VK_DRIVER_FILES", "driver.json")
            .env("VK_ICD_FILENAMES", "legacy.json")
            .env("VK_LOADER_DRIVERS_DISABLE", "user.json");
        if mode == "marked" {
            child.env("FLEA_VK_PIN", "1").env("VK_LOADER_DRIVERS_DISABLE", "flea.json");
        }
        let result = child.output().unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(result.status.success() && stdout.contains("1 passed"), "{mode}: {stdout}");
    }
}
