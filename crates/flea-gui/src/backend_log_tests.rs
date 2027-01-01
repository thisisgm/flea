//! Backend records pass through the binary's real startup logger and stderr in an isolated child.
use log::Level;
use std::process::Command;

const CHILD: &str = "FLEA_S6_BACKEND_LOG_CHILD";
const TEST: &str = "backend_log_tests::s6_backend_log_reports_selection_without_info_flood";
const VENDORED_TEST: &str =
    "backend_log_tests::vendored_platform_error_records_respect_file_filter";
const RENDERER: &str = "gpui_renderer_wgpu::wgpu_renderer";
const CONTEXT: &str = "gpui_renderer_wgpu::wgpu_context";
const PLATFORM: &str = "gpui_platform_linux::linux::platform";
const STALE_RENDERER: &str = "gpui_wgpu::wgpu_renderer";
const STALE_CONTEXT: &str = "gpui_wgpu::wgpu_context";

const VENDORED_CASES: &[(&str, Level, Option<&str>, &str, &str)] = &[
    (
        "vendored_platform_error",
        Level::Error,
        Some("source-git-0/gpui_platform_linux-0.3.0/src/linux/platform.rs"),
        "Event loop error: Wayland protocol error\n  object wl_surface@12: Surface already has a fifo",
        "flea: Event loop error: Wayland protocol error object wl_surface@12: Surface already has a fifo\n",
    ),
    (
        "unversioned_platform_error",
        Level::Error,
        Some("vendor/gpui_platform_linux/src/linux/platform.rs"),
        "Event loop error: Wayland socket closed\n  broken pipe",
        "flea: Event loop error: Wayland socket closed broken pipe\n",
    ),
    (
        "vendored_other_crate",
        Level::Error,
        Some("source-git-0/other_crate-0.1.0/src/linux/platform.rs"),
        "Event loop error: unrelated crate",
        "",
    ),
    (
        "vendored_extra_crate",
        Level::Error,
        Some("source-git-0/gpui_platform_linux_extra-0.3.0/src/linux/platform.rs"),
        "Event loop error: extra crate",
        "",
    ),
    (
        "vendored_other_file",
        Level::Error,
        Some("source-git-0/gpui_platform_linux-0.3.0/src/linux/other.rs"),
        "Event loop error: wrong file",
        "",
    ),
    (
        "vendored_no_file",
        Level::Error,
        None,
        "Event loop error: no file",
        "",
    ),
    (
        "vendored_warn_level",
        Level::Warn,
        Some("source-git-0/gpui_platform_linux-0.3.0/src/linux/platform.rs"),
        "Event loop warning: non-error level",
        "",
    ),
    (
        "vendored_empty_version",
        Level::Error,
        Some("source-git-0/gpui_platform_linux-/src/linux/platform.rs"),
        "Event loop error: empty version suffix",
        "",
    ),
];

fn emit_record(target: &str, level: Level, file: Option<&str>, message: &str) {
    let send = |args| {
        let record = log::Record::builder()
            .args(args)
            .level(level)
            .target(target)
            .file(file)
            .build();
        let logger = log::logger();
        if logger.enabled(record.metadata()) {
            logger.log(&record);
        }
    };
    send(format_args!("{message}"));
}

fn emit_vendored_case(case: &str) -> bool {
    if case == "vendored_no_fallthrough" {
        let file = Some("source-git-0/other_crate-0.1.0/src/linux/platform.rs");
        emit_record(
            "",
            Level::Error,
            file,
            "  Adapter \"Leak GPU\" (Gl) failed: bogus, trying next...",
        );
        emit_record(
            "",
            Level::Error,
            file,
            "Selected GPU adapter: \"Leak GPU\" (Vulkan)",
        );
        assert!(crate::backend_log::take_refusals().is_empty());
        return true;
    }
    let Some(&(_, level, file, message, _)) =
        VENDORED_CASES.iter().find(|&&(name, ..)| name == case)
    else {
        return false;
    };
    emit_record("", level, file, message);
    assert!(crate::backend_log::take_refusals().is_empty());
    true
}

pub(super) fn emit_if_requested() -> bool {
    let Ok(case) = std::env::var(CHILD) else {
        return false;
    };
    if case == "startup_env" {
        assert_eq!(std::env::var_os("XDG_ACTIVATION_TOKEN"), None);
        let child = Command::new("env").output().unwrap();
        assert!(child.status.success());
        let env_text = String::from_utf8_lossy(&child.stdout);
        assert!(
            !env_text
                .lines()
                .any(|line| line.starts_with("XDG_ACTIVATION_TOKEN=")),
            "child inherited XDG_ACTIVATION_TOKEN"
        );
        return true;
    }
    if emit_vendored_case(&case) {
        return true;
    }
    log::info!(target: "wgpu_core", "unrelated driver info");
    log::info!(target: CONTEXT, "unrelated context info");
    log::warn!(target: RENDERER, "unrelated renderer warning");
    log::info!(target: PLATFORM, "unrelated platform info");
    log::warn!(target: PLATFORM, "unrelated platform warning");
    // Stale crate targets from before the renderer split must never be matched.
    log::warn!(target: STALE_RENDERER, "No usable Backends(VULKAN) adapter for this window: stale target");
    log::info!(target: STALE_CONTEXT, "Selected GPU adapter: {:?} (Vulkan)", "Stale GPU");
    if case == "platform_error" {
        log::error!(
            target: PLATFORM,
            "Event loop error: Wayland protocol error\n  object wl_surface@12: Surface already has a fifo"
        );
        return true;
    }
    if case == "fallback" || case == "two_windows" {
        log::warn!(target: RENDERER, "No usable Backends(VULKAN) adapter for this window: Failed to create surface: no Vulkan driver\n  loader found no ICD");
    }
    if case == "hardware_fallback" {
        log::warn!(target: RENDERER, "No usable hardware Backends(VULKAN) adapter for this window: Failed to create surface: no Vulkan driver\n  loader found no ICD");
    }
    if case == "fallback" {
        log::info!(target: CONTEXT, "  Adapter {:?} (Vulkan) failed: Failed to create wgpu device: Parent device is lost, trying next...", "Test GPU");
    }
    if case == "refused" {
        log::info!(target: CONTEXT, "  Adapter {:?} (Gl) failed: Failed to create wgpu device: Limit\n  'max_storage_buffer_binding_size' value 134217728 is better than allowed 0, trying next...", "Test GPU");
    } else if case == "vulkan" {
        log::info!(target: CONTEXT, "Selected GPU adapter: {:?} (Vulkan)", "Test GPU");
    } else if case == "prewarmed" {
        log::info!(target: CONTEXT, "Selected prewarmed GPU (configured=true): {} (Vulkan)", "Test GPU");
    } else if case == "configured_gl" {
        log::info!(target: CONTEXT, "Selected GPU (passed configuration test): {} (Gl)", "Test GPU");
        log::info!(target: CONTEXT, "Selected GPU adapter: {:?} (Gl)", "Test GPU");
    } else {
        log::info!(target: CONTEXT, "Selected GPU adapter: {:?} (Gl)", "Test GPU");
    }
    if case == "two_windows" {
        log::info!(target: CONTEXT, "Selected GPU adapter: {:?} (Vulkan)", "Second GPU");
    }
    // A selection drops the refusals before it, so only a start that opened no window prints any here.
    for refusal in crate::backend_log::take_refusals() {
        eprintln!("{refusal}");
    }
    true
}

#[test]
fn s6_backend_log_reports_selection_without_info_flood() {
    if std::env::var_os(CHILD).is_some() {
        super::main();
        return;
    }
    let fallback = "flea: Vulkan is unusable, Failed to create surface: no Vulkan driver loader found no ICD, so the window starts on OpenGL (\"Test GPU\")\n";
    for (case, expected) in [
        (
            "vulkan",
            "flea: the window starts on Vulkan (\"Test GPU\")\n".to_owned(),
        ),
        (
            "prewarmed",
            "flea: the window starts on Vulkan (Test GPU)\n".to_owned(),
        ),
        (
            "configured_gl",
            "flea: the window starts on OpenGL (\"Test GPU\")\n".to_owned(),
        ),
        (
            "gl",
            "flea: the window starts on OpenGL (\"Test GPU\")\n".to_owned(),
        ),
        ("fallback", fallback.to_owned()),
        ("hardware_fallback", fallback.to_owned()),
        (
            "two_windows",
            format!("{fallback}flea: the window starts on Vulkan (\"Second GPU\")\n"),
        ),
        (
            "refused",
            "\"Test GPU\" (Gl) was refused: Failed to create wgpu device: Limit 'max_storage_buffer_binding_size' value 134217728 is better than allowed 0\n".to_owned(),
        ),
        (
            "platform_error",
            "flea: Event loop error: Wayland protocol error object wl_surface@12: Surface already has a fifo\n".to_owned(),
        ),
    ] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, case)
            .output()
            .unwrap();
        assert!(output.status.success(), "{case}: {output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            expected,
            "{case}"
        );
    }
}

#[test]
fn vendored_platform_error_records_respect_file_filter() {
    if std::env::var_os(CHILD).is_some() {
        super::main();
        return;
    }
    for (case, expected) in VENDORED_CASES
        .iter()
        .map(|&(name, _, _, _, expected)| (name, expected))
        .chain(std::iter::once(("vendored_no_fallthrough", "")))
    {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", VENDORED_TEST, "--nocapture"])
            .env(CHILD, case)
            .output()
            .unwrap();
        assert!(output.status.success(), "{case}: {output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            expected,
            "{case}"
        );
    }
}

#[test]
fn startup_environment_is_stripped_before_threads_or_children() {
    if std::env::var_os(CHILD).is_some() {
        super::main();
        return;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "backend_log_tests::startup_environment_is_stripped_before_threads_or_children",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CHILD, "startup_env")
        .env("XDG_ACTIVATION_TOKEN", "flea-launch-token")
        .env_remove("GPUI_HEADLESS")
        .env_remove("ZED_HEADLESS")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
